//! Zstandard compression sampling and streaming spool creation
//! (`docs/03_PROTOCOL_SPECIFICATION.md` §10, `docs/11_DEPENDENCY_LICENSE_MATRIX.md` §7).
//!
//! Compression happens once, on the whole transformed stream, before block splitting: `otx-fec`
//! then encodes each fixed-size slice of the (possibly compressed) stream independently. All I/O
//! runs inside [`tokio::task::spawn_blocking`], since the `zstd` crate has no async API. Spool ACL
//! hardening (`docs/05_SECURITY_THREAT_MODEL.md` "restrictive local permissions") is Goal 8's
//! hardware/OS-hardening concern; this module only streams bytes through Zstandard.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use sha2::{Digest, Sha256};

/// Up to 4 MiB of distributed samples (`docs/03` §10 step 2).
pub const MAX_SAMPLE_BYTES: u64 = 4 * 1024 * 1024;
/// Minimum expected size savings (5%) to prefer compression (`docs/03` §10 step 3).
pub const MIN_SAVINGS_RATIO: f64 = 0.05;
/// Default Zstandard compression level.
pub const DEFAULT_LEVEL: i32 = 3;

/// Number of evenly spaced segments sampled across the source file.
const SAMPLE_SEGMENTS: u64 = 8;
/// I/O buffer size used when streaming a source through the encoder or decoder.
const COPY_BUFFER_BYTES: usize = 64 * 1024;

/// Errors sampling or spooling a compressed copy of a source file.
#[derive(Debug, thiserror::Error)]
pub enum CompressionError {
    /// An I/O operation failed reading the source, or reading/writing the spool.
    #[error("I/O error during compression: {0}")]
    Io(#[from] std::io::Error),
    /// The requested compression level is outside `zstd`'s accepted range.
    #[error("compression level {level} is outside the accepted range {min}..={max}")]
    LevelOutOfRange {
        /// The rejected level.
        level: i32,
        /// The minimum accepted level.
        min: i32,
        /// The maximum accepted level.
        max: i32,
    },
    /// The blocking compression task panicked or was cancelled.
    #[error("the blocking compression task did not complete")]
    TaskFailed,
}

/// Result of sampling a source file's compressibility (`docs/03` §10 step 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompressionSample {
    sampled_bytes: u64,
    compressed_bytes: u64,
}

impl CompressionSample {
    /// Whether compressing the full stream is expected to save at least `min_ratio` (for example
    /// `0.05` for 5%). Always `false` if nothing was sampled (an empty source).
    #[must_use]
    pub fn meets_savings_threshold(&self, min_ratio: f64) -> bool {
        if self.sampled_bytes == 0 {
            return false;
        }
        (1.0 - (as_f64(self.compressed_bytes) / as_f64(self.sampled_bytes))) >= min_ratio
    }

    /// Total bytes sampled.
    #[must_use]
    pub const fn sampled_bytes(&self) -> u64 {
        self.sampled_bytes
    }

    /// Compressed size of the sampled bytes.
    #[must_use]
    pub const fn compressed_bytes(&self) -> u64 {
        self.compressed_bytes
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "compressibility ratio is a heuristic sample-based estimate, not an exact accounting figure"
)]
const fn as_f64(value: u64) -> f64 {
    value as f64
}

/// Reads up to `max_sample_bytes` distributed evenly across `path` and reports how well
/// Zstandard compresses the concatenated sample (`docs/03` §10 step 2).
///
/// # Errors
/// Returns [`CompressionError::Io`] if the file cannot be opened or read, or
/// [`CompressionError::TaskFailed`] if the blocking sampling task panics.
pub async fn sample_compressibility(
    path: &Path,
    max_sample_bytes: u64,
) -> Result<CompressionSample, CompressionError> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || sample_compressibility_blocking(&path, max_sample_bytes))
        .await
        .map_err(|_| CompressionError::TaskFailed)?
}

fn sample_compressibility_blocking(
    path: &Path,
    max_sample_bytes: u64,
) -> Result<CompressionSample, CompressionError> {
    let mut file = std::fs::File::open(path)?;
    let file_len = file.metadata()?.len();
    if file_len == 0 || max_sample_bytes == 0 {
        return Ok(CompressionSample {
            sampled_bytes: 0,
            compressed_bytes: 0,
        });
    }

    // Partition the file into `SAMPLE_SEGMENTS` non-overlapping, contiguous regions and read at
    // most `per_segment_cap` bytes from the start of each. Bounding each read by the region's own
    // span (not just the remaining file length) is essential: otherwise a file smaller than
    // `max_sample_bytes` would have every segment read from its offset all the way to EOF,
    // sampling the same overlapping suffix repeatedly and making the concatenated sample look far
    // more compressible than the file actually is.
    let per_segment_cap = (max_sample_bytes / SAMPLE_SEGMENTS).max(1);
    let mut sample = Vec::new();
    for segment in 0..SAMPLE_SEGMENTS {
        let start = (file_len * segment) / SAMPLE_SEGMENTS;
        let end = (file_len * (segment + 1)) / SAMPLE_SEGMENTS;
        let segment_span = end.saturating_sub(start);
        let take = usize::try_from(per_segment_cap.min(segment_span)).unwrap_or(0);
        if take == 0 {
            continue;
        }
        file.seek(SeekFrom::Start(start))?;
        let mut chunk = vec![0u8; take];
        let read_len = file.read(&mut chunk)?;
        chunk.truncate(read_len);
        sample.extend_from_slice(&chunk);
    }

    let sampled_bytes = u64::try_from(sample.len()).unwrap_or(u64::MAX);
    let compressed = zstd::bulk::compress(&sample, DEFAULT_LEVEL)?;
    let compressed_bytes = u64::try_from(compressed.len()).unwrap_or(u64::MAX);
    Ok(CompressionSample {
        sampled_bytes,
        compressed_bytes,
    })
}

/// The transformed stream's length and digest after compressing into a spool
/// (`docs/03_PROTOCOL_SPECIFICATION.md` §9.2 manifest fields).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompressedSpool {
    /// The compressed stream's total length.
    pub transformed_len: u64,
    /// SHA-256 of the compressed stream.
    pub transformed_sha256: [u8; 32],
}

fn check_level(level: i32) -> Result<(), CompressionError> {
    let range = zstd::compression_level_range();
    if range.contains(&level) {
        Ok(())
    } else {
        Err(CompressionError::LevelOutOfRange {
            level,
            min: *range.start(),
            max: *range.end(),
        })
    }
}

/// Streams `source_path` through Zstandard into `spool_path` (created or truncated).
///
/// Reports the transformed length and digest (`docs/03` §10 step 3). Bounded-memory: the source
/// is never buffered whole (`docs/14_CODING_STANDARDS.md` §11). `pledged_source_size` and
/// `checksum_enabled` are written into the frame header/footer exactly as
/// `otx_protocol::CompressionSpec::Zstd` records them, so the receiver's decoder settings need no
/// out-of-band negotiation beyond the manifest.
///
/// # Errors
/// Returns [`CompressionError::LevelOutOfRange`] if `level` is outside `zstd`'s accepted range,
/// [`CompressionError::Io`] on a read/write failure, or [`CompressionError::TaskFailed`] if the
/// blocking compression task panics.
pub async fn compress_to_spool(
    source_path: &Path,
    spool_path: &Path,
    level: i32,
    pledged_source_size: u64,
    checksum_enabled: bool,
) -> Result<CompressedSpool, CompressionError> {
    check_level(level)?;
    let source_path = source_path.to_path_buf();
    let spool_path = spool_path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        compress_to_spool_blocking(
            &source_path,
            &spool_path,
            level,
            pledged_source_size,
            checksum_enabled,
        )
    })
    .await
    .map_err(|_| CompressionError::TaskFailed)?
}

fn compress_to_spool_blocking(
    source_path: &Path,
    spool_path: &Path,
    level: i32,
    pledged_source_size: u64,
    checksum_enabled: bool,
) -> Result<CompressedSpool, CompressionError> {
    let mut source = std::fs::File::open(source_path)?;
    let spool_file = std::fs::File::create(spool_path)?;
    let hashing = HashingWriter::new(spool_file);

    let mut encoder = zstd::stream::write::Encoder::new(hashing, level)?;
    encoder.set_pledged_src_size(Some(pledged_source_size))?;
    encoder.include_checksum(checksum_enabled)?;

    let mut buf = vec![0u8; COPY_BUFFER_BYTES];
    loop {
        let read_len = source.read(&mut buf)?;
        if read_len == 0 {
            break;
        }
        encoder.write_all(buf.get(..read_len).unwrap_or(&[]))?;
    }
    let hashing = encoder.finish()?;

    Ok(CompressedSpool {
        transformed_len: hashing.written,
        transformed_sha256: hashing.hasher.finalize().into(),
    })
}

/// The original stream's length and digest after decompressing a committed transformed stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecompressedOutput {
    /// The decompressed (original) stream's total length.
    pub original_len: u64,
    /// SHA-256 of the decompressed (original) stream.
    pub original_sha256: [u8; 32],
}

/// Streams `transformed_path` through a Zstandard decoder into `destination_path` (created or
/// truncated).
///
/// Reports the original stream's length and digest. This is the receiver-side mirror of
/// [`compress_to_spool`], run once a stream's blocks are all verified and reassembled (`docs/03`
/// §10's compression step, undone before the final commit).
///
/// # Errors
/// Returns [`CompressionError::Io`] if the transformed stream is not valid Zstandard framing or
/// any read/write fails, or [`CompressionError::TaskFailed`] if the blocking task panics.
pub async fn decompress_from_spool(
    transformed_path: &Path,
    destination_path: &Path,
) -> Result<DecompressedOutput, CompressionError> {
    let transformed_path = transformed_path.to_path_buf();
    let destination_path = destination_path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        decompress_from_spool_blocking(&transformed_path, &destination_path)
    })
    .await
    .map_err(|_| CompressionError::TaskFailed)?
}

fn decompress_from_spool_blocking(
    transformed_path: &Path,
    destination_path: &Path,
) -> Result<DecompressedOutput, CompressionError> {
    let transformed = std::fs::File::open(transformed_path)?;
    let destination_file = std::fs::File::create(destination_path)?;
    let mut hashing = HashingWriter::new(destination_file);

    let mut decoder = zstd::stream::read::Decoder::new(transformed)?;
    std::io::copy(&mut decoder, &mut hashing)?;
    hashing.flush()?;

    Ok(DecompressedOutput {
        original_len: hashing.written,
        original_sha256: hashing.hasher.finalize().into(),
    })
}

/// Wraps a writer, hashing and counting exactly the bytes that actually reach it.
struct HashingWriter<W> {
    inner: W,
    hasher: Sha256,
    written: u64,
}

impl<W> HashingWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
            written: 0,
        }
    }
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.write(buf)?;
        if let Some(chunk) = buf.get(..written) {
            self.hasher.update(chunk);
        }
        self.written += u64::try_from(written).unwrap_or(0);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{
        CompressionError, DEFAULT_LEVEL, MAX_SAMPLE_BYTES, MIN_SAVINGS_RATIO, compress_to_spool,
        decompress_from_spool, sample_compressibility,
    };

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn highly_compressible(len: usize) -> Vec<u8> {
        vec![0x42u8; len]
    }

    fn incompressible(len: usize) -> Vec<u8> {
        use sha2::{Digest, Sha256};
        let mut out = Vec::with_capacity(len);
        let mut counter = 0u64;
        while out.len() < len {
            let digest = Sha256::digest(counter.to_be_bytes());
            out.extend_from_slice(&digest);
            counter += 1;
        }
        out.truncate(len);
        out
    }

    fn mixed(len: usize) -> Vec<u8> {
        let mut out = highly_compressible(len / 2);
        out.extend(incompressible(len - out.len()));
        out
    }

    #[tokio::test]
    async fn highly_compressible_sample_meets_savings_threshold() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("source.bin");
        tokio::fs::write(&path, highly_compressible(200_000)).await?;

        let sample = sample_compressibility(&path, MAX_SAMPLE_BYTES).await?;
        assert!(sample.meets_savings_threshold(MIN_SAVINGS_RATIO));
        Ok(())
    }

    #[tokio::test]
    async fn incompressible_sample_does_not_meet_savings_threshold() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("source.bin");
        tokio::fs::write(&path, incompressible(200_000)).await?;

        let sample = sample_compressibility(&path, MAX_SAMPLE_BYTES).await?;
        assert!(!sample.meets_savings_threshold(MIN_SAVINGS_RATIO));
        Ok(())
    }

    #[tokio::test]
    async fn empty_file_sample_never_meets_savings_threshold() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("source.bin");
        tokio::fs::write(&path, []).await?;

        let sample = sample_compressibility(&path, MAX_SAMPLE_BYTES).await?;
        assert_eq!(sample.sampled_bytes(), 0);
        assert!(!sample.meets_savings_threshold(MIN_SAVINGS_RATIO));
        Ok(())
    }

    async fn round_trip_through_spool(content: &[u8]) -> TestResult {
        use sha2::{Digest, Sha256};

        let dir = tempfile::tempdir()?;
        let source_path = dir.path().join("source.bin");
        let spool_path = dir.path().join("spool.zst");
        let destination_path = dir.path().join("destination.bin");
        tokio::fs::write(&source_path, content).await?;

        let spool = compress_to_spool(
            &source_path,
            &spool_path,
            DEFAULT_LEVEL,
            u64::try_from(content.len())?,
            true,
        )
        .await?;

        let spool_bytes = tokio::fs::read(&spool_path).await?;
        assert_eq!(spool.transformed_len, u64::try_from(spool_bytes.len())?);
        let expected_transformed_sha256: [u8; 32] = Sha256::digest(&spool_bytes).into();
        assert_eq!(spool.transformed_sha256, expected_transformed_sha256);

        let decompressed = decompress_from_spool(&spool_path, &destination_path).await?;
        let destination_bytes = tokio::fs::read(&destination_path).await?;
        assert_eq!(destination_bytes, content);
        assert_eq!(decompressed.original_len, u64::try_from(content.len())?);
        let expected_original_sha256: [u8; 32] = Sha256::digest(content).into();
        assert_eq!(decompressed.original_sha256, expected_original_sha256);
        Ok(())
    }

    #[tokio::test]
    async fn highly_compressible_file_round_trips_through_the_spool() -> TestResult {
        round_trip_through_spool(&highly_compressible(300_000)).await
    }

    #[tokio::test]
    async fn incompressible_file_round_trips_through_the_spool() -> TestResult {
        round_trip_through_spool(&incompressible(300_000)).await
    }

    #[tokio::test]
    async fn mixed_file_round_trips_through_the_spool() -> TestResult {
        round_trip_through_spool(&mixed(300_000)).await
    }

    #[tokio::test]
    async fn empty_file_round_trips_through_the_spool() -> TestResult {
        round_trip_through_spool(&[]).await
    }

    #[tokio::test]
    async fn out_of_range_level_is_rejected() -> TestResult {
        let dir = tempfile::tempdir()?;
        let source_path = dir.path().join("source.bin");
        let spool_path = dir.path().join("spool.zst");
        tokio::fs::write(&source_path, b"hello").await?;

        let result = compress_to_spool(&source_path, &spool_path, 9_999, 5, false).await;
        assert!(matches!(
            result,
            Err(CompressionError::LevelOutOfRange { level: 9_999, .. })
        ));
        Ok(())
    }
}

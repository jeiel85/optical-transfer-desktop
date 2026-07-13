//! Bounded-memory file fingerprints used to detect a source or partial file changing across a
//! restart (`docs/03_PROTOCOL_SPECIFICATION.md` §16.2, `schemas/resume-journal.schema.json`).

use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};

use crate::error::StorageError;

/// Number of sampled windows for files larger than the inline-read threshold.
///
/// A full-file digest already exists in the manifest (`original_sha256`/`transformed_sha256`);
/// this fingerprint only needs to cheaply catch an obviously different file before resume
/// reconciliation touches block data, so sampling stays bounded regardless of file size.
const SAMPLE_WINDOWS: u64 = 8;
/// Byte length of each sampled window.
const WINDOW_LEN: u64 = 64 * 1024;

/// A cheap, bounded proof that a file's content likely matches what a journal was created for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFingerprint {
    /// File size in bytes at the time the fingerprint was computed.
    pub size: u64,
    /// Modification time as Unix seconds, if the filesystem exposes one.
    pub modified_unix_seconds: Option<i64>,
    /// SHA-256 over the size, sampled-window offsets, and sampled-window bytes.
    pub sample_hash: [u8; 32],
}

impl FileFingerprint {
    /// Computes a fingerprint for the file at `path`.
    ///
    /// Reads at most `SAMPLE_WINDOWS * WINDOW_LEN` bytes (512 KiB) regardless of file size.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Io`] if the file cannot be opened, its metadata cannot be read, or
    /// a sampled window cannot be read in full.
    pub async fn compute(path: &Path) -> Result<Self, StorageError> {
        let mut file = tokio::fs::File::open(path)
            .await
            .map_err(|source| io_err("open", path, source))?;
        let metadata = file
            .metadata()
            .await
            .map_err(|source| io_err("stat", path, source))?;
        let size = metadata.len();
        let modified_unix_seconds = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .and_then(|duration| i64::try_from(duration.as_secs()).ok());

        let mut hasher = Sha256::new();
        hasher.update(size.to_le_bytes());

        for (offset, len) in sample_windows(size) {
            file.seek(SeekFrom::Start(offset))
                .await
                .map_err(|source| io_err("seek", path, source))?;
            let len_usize = usize::try_from(len).map_err(|_| StorageError::UnsafeName {
                reason: "fingerprint window length does not fit in usize",
            })?;
            let mut buf = vec![0u8; len_usize];
            file.read_exact(&mut buf)
                .await
                .map_err(|source| io_err("read", path, source))?;
            hasher.update(offset.to_le_bytes());
            hasher.update(&buf);
        }

        Ok(Self {
            size,
            modified_unix_seconds,
            sample_hash: hasher.finalize().into(),
        })
    }

    /// Reports whether `self` is consistent with a file that has not changed since `other` was
    /// computed. Size and sample hash must match exactly; a missing modification time on either
    /// side is not treated as a mismatch because some filesystems do not expose it.
    #[must_use]
    pub fn is_unchanged_from(&self, other: &Self) -> bool {
        self.size == other.size && self.sample_hash == other.sample_hash
    }

    /// A sentinel fingerprint meaning "not yet established": a receiver's initial journal has no
    /// sender-side source fingerprint until the first resume offer presents one.
    #[must_use]
    pub const fn unknown() -> Self {
        Self {
            size: 0,
            modified_unix_seconds: None,
            sample_hash: [0u8; 32],
        }
    }
}

/// Returns non-overlapping `(offset, len)` windows covering at most
/// `SAMPLE_WINDOWS * WINDOW_LEN` bytes of a file of the given `size`.
///
/// Files at or under that bound are read as a single window so small files are fingerprinted in
/// full; larger files are sampled evenly, always including the first and last window, so a
/// change anywhere in a small header/trailer region or a shift in file length is detected.
fn sample_windows(size: u64) -> Vec<(u64, u64)> {
    if size == 0 {
        return Vec::new();
    }
    if size <= WINDOW_LEN.saturating_mul(SAMPLE_WINDOWS) {
        return vec![(0, size)];
    }
    let mut windows = Vec::with_capacity(usize::try_from(SAMPLE_WINDOWS).unwrap_or(0));
    let last_offset = size - WINDOW_LEN;
    let stride = last_offset / (SAMPLE_WINDOWS - 1);
    for i in 0..SAMPLE_WINDOWS {
        let offset = if i + 1 == SAMPLE_WINDOWS {
            last_offset
        } else {
            i * stride
        };
        windows.push((offset, WINDOW_LEN));
    }
    windows
}

fn io_err(operation: &'static str, path: &Path, source: std::io::Error) -> StorageError {
    StorageError::Io {
        operation,
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    reason = "panicking on an unexpected index is the correct test-failure behavior"
)]
mod tests {
    use super::FileFingerprint;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[tokio::test]
    async fn identical_content_yields_identical_fingerprint() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path_a = dir.path().join("a.bin");
        let path_b = dir.path().join("b.bin");
        let content = vec![0x5Au8; 5 * 1024 * 1024];
        tokio::fs::write(&path_a, &content).await?;
        tokio::fs::write(&path_b, &content).await?;

        let a = FileFingerprint::compute(&path_a).await?;
        let b = FileFingerprint::compute(&path_b).await?;

        assert_eq!(a.size, content.len() as u64);
        assert!(a.is_unchanged_from(&b));
        Ok(())
    }

    #[tokio::test]
    async fn a_single_changed_byte_changes_the_fingerprint() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path_a = dir.path().join("a.bin");
        let path_b = dir.path().join("b.bin");
        let mut content = vec![0x5Au8; 5 * 1024 * 1024];
        tokio::fs::write(&path_a, &content).await?;
        // Flip one byte well inside a sampled window (offset 0 is always sampled).
        content[10] ^= 0xFF;
        tokio::fs::write(&path_b, &content).await?;

        let a = FileFingerprint::compute(&path_a).await?;
        let b = FileFingerprint::compute(&path_b).await?;

        assert!(!a.is_unchanged_from(&b));
        Ok(())
    }

    #[tokio::test]
    async fn empty_file_is_deterministic() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("empty.bin");
        tokio::fs::write(&path, []).await?;

        let fingerprint = FileFingerprint::compute(&path).await?;

        assert_eq!(fingerprint.size, 0);
        assert!(fingerprint.is_unchanged_from(&fingerprint.clone()));
        Ok(())
    }

    #[tokio::test]
    async fn small_file_under_sample_bound_is_hashed_in_full() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path_a = dir.path().join("a.bin");
        let path_b = dir.path().join("b.bin");
        let mut content = vec![0u8; 4096];
        tokio::fs::write(&path_a, &content).await?;
        content[2048] ^= 1;
        tokio::fs::write(&path_b, &content).await?;

        let a = FileFingerprint::compute(&path_a).await?;
        let b = FileFingerprint::compute(&path_b).await?;

        assert!(!a.is_unchanged_from(&b));
        Ok(())
    }
}

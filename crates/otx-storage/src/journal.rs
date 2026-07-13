//! Versioned, crash-safe per-stream resume journal (`docs/06_STATE_MACHINES_AND_DATA_MODEL.md`
//! §10, `schemas/resume-journal.schema.json`).
//!
//! One journal file tracks exactly one stream. It never stores session traffic keys, ephemeral
//! private keys, raw resume capabilities, or file content (`docs/05_SECURITY_THREAT_MODEL.md`
//! §9.1).

use std::path::Path;

use otx_protocol::{BlockIndex, StreamUuid, TransferDirection};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::error::StorageError;
use crate::fingerprint::FileFingerprint;

/// Current on-disk journal schema version. Bump and add migration handling before changing the
/// [`TransferJournalV1`] field set (`docs/15_API_CONTRACTS.md` §16).
pub const JOURNAL_FORMAT_VERSION: u16 = 1;

/// Journal envelope magic bytes (distinct from the OTX/1 wire magic).
const JOURNAL_MAGIC: [u8; 4] = *b"OJN1";
/// Bound matching `schemas/resume-journal.schema.json` `verifiedBlocks.maxItems`.
const MAX_VERIFIED_BLOCKS: usize = 16_777_216;
/// Bound matching `schemas/resume-journal.schema.json` `resumeSecretRef.maxLength`.
const MAX_SECRET_REF_BYTES: usize = 256;
/// Conservative leaf-filename length bound; the full sanitizer belongs to Goal 5.
const MAX_SANITIZED_NAME_BYTES: usize = 255;

/// A crash-safe, versioned record of one stream's resume state.
///
/// Superset of `schemas/resume-journal.schema.json`: every field required by that reference
/// schema is present (`format_version` ~ `formatVersion`, `source_fingerprint` ~
/// `sourceFingerprint`, etc.); `stream_uuid`, `direction`, `sanitized_name`, `original_len`,
/// `transformed_len`, `block_size`, `block_count`, and `final_block_len` are additive fields a
/// receiver needs to validate and reconcile block state that the logical reference schema leaves
/// to the surrounding manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferJournalV1 {
    /// On-disk schema version; must equal [`JOURNAL_FORMAT_VERSION`].
    pub format_version: u16,
    /// Identity of this journal instance (regenerated if the stream restarts from zero).
    pub journal_id: Uuid,
    /// Stable, wire-shared identity of the stream this journal tracks.
    pub stream_uuid: StreamUuid,
    /// Whether the local endpoint is sending or receiving this stream.
    pub direction: TransferDirection,
    /// When this journal was first created, as Unix milliseconds.
    pub created_at_unix_ms: i64,
    /// When this journal was last checkpointed, as Unix milliseconds.
    pub updated_at_unix_ms: i64,
    /// SHA-256 of the accepted manifest this journal was opened for.
    pub manifest_hash: [u8; 32],
    /// Sanitized leaf display/file name for this stream.
    pub sanitized_name: String,
    /// Original (pre-transform) file length in bytes.
    pub original_len: u64,
    /// Transformed (on-wire) stream length in bytes.
    pub transformed_len: u64,
    /// Logical length of every block except the final one.
    pub block_size: u32,
    /// Total number of blocks in the transformed stream.
    pub block_count: u32,
    /// Logical length of the final block (may be shorter than `block_size`).
    pub final_block_len: u32,
    /// Sender-side source-file fingerprint, or [`FileFingerprint::unknown`] until a resume offer
    /// presents one.
    pub source_fingerprint: FileFingerprint,
    /// Fingerprint of this endpoint's own partial file, refreshed at each checkpoint.
    pub partial_fingerprint: FileFingerprint,
    /// Sorted, deduplicated, verified block indices (`docs/06` §10 `completed_blocks`, renamed
    /// to match `verifiedBlocks` in the reference schema).
    pub verified_blocks: Vec<BlockIndex>,
    /// Sum of the logical lengths of every block in `verified_blocks`.
    pub verified_transformed_bytes: u64,
    /// `SHA-256(resume_capability)`; the raw capability is never stored here.
    pub resume_capability_hash: [u8; 32],
    /// `ResumeSecretStore` reference for a sending stream; always `None` for a receiving stream
    /// (`docs/06` §10).
    pub resume_secret_ref: Option<String>,
}

impl TransferJournalV1 {
    /// Builds a new journal for a freshly accepted stream with no verified blocks yet.
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors the persisted field set 1:1"
    )]
    #[must_use]
    pub fn new_receiving(
        now_unix_ms: i64,
        stream_uuid: StreamUuid,
        manifest_hash: [u8; 32],
        sanitized_name: String,
        original_len: u64,
        transformed_len: u64,
        block_size: u32,
        block_count: u32,
        final_block_len: u32,
        source_fingerprint: FileFingerprint,
        partial_fingerprint: FileFingerprint,
        resume_capability_hash: [u8; 32],
    ) -> Self {
        Self {
            format_version: JOURNAL_FORMAT_VERSION,
            journal_id: Uuid::new_v4(),
            stream_uuid,
            direction: TransferDirection::Receiving,
            created_at_unix_ms: now_unix_ms,
            updated_at_unix_ms: now_unix_ms,
            manifest_hash,
            sanitized_name,
            original_len,
            transformed_len,
            block_size,
            block_count,
            final_block_len,
            source_fingerprint,
            partial_fingerprint,
            verified_blocks: Vec::new(),
            verified_transformed_bytes: 0,
            resume_capability_hash,
            resume_secret_ref: None,
        }
    }

    /// Builds a new journal for a stream this endpoint is sending, given its protected
    /// `ResumeSecretStore` reference. A sending journal has no receiver-owned partial file, so
    /// `partial_fingerprint` is always [`FileFingerprint::unknown`].
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors the persisted field set 1:1"
    )]
    #[must_use]
    pub fn new_sending(
        now_unix_ms: i64,
        stream_uuid: StreamUuid,
        manifest_hash: [u8; 32],
        sanitized_name: String,
        original_len: u64,
        transformed_len: u64,
        block_size: u32,
        block_count: u32,
        final_block_len: u32,
        source_fingerprint: FileFingerprint,
        resume_capability_hash: [u8; 32],
        resume_secret_ref: String,
    ) -> Self {
        Self {
            format_version: JOURNAL_FORMAT_VERSION,
            journal_id: Uuid::new_v4(),
            stream_uuid,
            direction: TransferDirection::Sending,
            created_at_unix_ms: now_unix_ms,
            updated_at_unix_ms: now_unix_ms,
            manifest_hash,
            sanitized_name,
            original_len,
            transformed_len,
            block_size,
            block_count,
            final_block_len,
            source_fingerprint,
            partial_fingerprint: FileFingerprint::unknown(),
            verified_blocks: Vec::new(),
            verified_transformed_bytes: 0,
            resume_capability_hash,
            resume_secret_ref: Some(resume_secret_ref),
        }
    }

    /// Records one verified block, keeping `verified_blocks` sorted and deduplicated and
    /// advancing `verified_transformed_bytes`. Idempotent: re-reporting an already-verified block
    /// is a no-op.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::BlockOutOfBounds`] if `index` is not below `block_count`.
    pub fn record_verified_block(
        &mut self,
        now_unix_ms: i64,
        index: BlockIndex,
    ) -> Result<(), StorageError> {
        if index.0 >= self.block_count {
            return Err(StorageError::BlockOutOfBounds {
                index,
                block_count: self.block_count,
            });
        }
        if let Err(insert_at) = self.verified_blocks.binary_search(&index) {
            self.verified_blocks.insert(insert_at, index);
            let block_len = self.expected_block_len(index);
            self.verified_transformed_bytes =
                self.verified_transformed_bytes.saturating_add(block_len);
            self.updated_at_unix_ms = now_unix_ms;
        }
        Ok(())
    }

    /// Logical byte length of block `index`, accounting for a short final block. Callers should
    /// bounds-check `index` against `block_count` themselves; an out-of-bounds index is treated
    /// as a full-size block rather than a panic.
    #[must_use]
    pub fn expected_block_len(&self, index: BlockIndex) -> u64 {
        if index.0 + 1 == self.block_count {
            u64::from(self.final_block_len)
        } else {
            u64::from(self.block_size)
        }
    }

    /// Reports whether every block has been verified.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.verified_blocks.len() == self.block_count as usize
    }

    /// Validates structural invariants that must hold both before writing and after reading.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::JournalUnsupportedVersion`] or [`StorageError::JournalInvalid`]
    /// describing the first violated invariant.
    pub fn validate(&self) -> Result<(), StorageError> {
        if self.format_version != JOURNAL_FORMAT_VERSION {
            return Err(StorageError::JournalUnsupportedVersion {
                found: self.format_version,
                expected: JOURNAL_FORMAT_VERSION,
            });
        }
        if self.sanitized_name.is_empty() || self.sanitized_name.len() > MAX_SANITIZED_NAME_BYTES {
            return Err(StorageError::JournalInvalid {
                reason: "sanitized_name is empty or exceeds the leaf-name length bound",
            });
        }
        if self.sanitized_name.contains(['/', '\\']) {
            return Err(StorageError::JournalInvalid {
                reason: "sanitized_name must be a single path component",
            });
        }
        let expected_len = u64::from(self.block_size)
            .checked_mul(u64::from(self.block_count.saturating_sub(1)))
            .and_then(|full_blocks_len| {
                full_blocks_len.checked_add(u64::from(self.final_block_len))
            });
        match (self.block_count, expected_len) {
            (0, _) if self.transformed_len == 0 => {}
            (0, _) => {
                return Err(StorageError::JournalInvalid {
                    reason: "block_count is zero but transformed_len is nonzero",
                });
            }
            (_, None) => {
                return Err(StorageError::JournalInvalid {
                    reason: "block_size/block_count/final_block_len arithmetic overflows",
                });
            }
            (_, Some(expected)) if expected != self.transformed_len => {
                return Err(StorageError::JournalInvalid {
                    reason: "block_size/block_count/final_block_len is inconsistent with transformed_len",
                });
            }
            (_, Some(_)) => {
                if self.final_block_len == 0 || self.final_block_len > self.block_size {
                    return Err(StorageError::JournalInvalid {
                        reason: "final_block_len must be in 1..=block_size",
                    });
                }
            }
        }
        if self.verified_blocks.len() > MAX_VERIFIED_BLOCKS {
            return Err(StorageError::JournalInvalid {
                reason: "verified_blocks exceeds the maximum item bound",
            });
        }
        if !self.verified_blocks.is_sorted() {
            return Err(StorageError::JournalInvalid {
                reason: "verified_blocks must be sorted",
            });
        }
        if self
            .verified_blocks
            .windows(2)
            .any(|pair| matches!(pair, [a, b] if a == b))
        {
            return Err(StorageError::JournalInvalid {
                reason: "verified_blocks must not contain duplicates",
            });
        }
        if self
            .verified_blocks
            .last()
            .is_some_and(|last| last.0 >= self.block_count)
        {
            return Err(StorageError::JournalInvalid {
                reason: "verified_blocks contains an index beyond block_count",
            });
        }
        if let Some(secret_ref) = &self.resume_secret_ref
            && secret_ref.len() > MAX_SECRET_REF_BYTES
        {
            return Err(StorageError::JournalInvalid {
                reason: "resume_secret_ref exceeds the maximum length bound",
            });
        }
        if self.direction == TransferDirection::Receiving && self.resume_secret_ref.is_some() {
            return Err(StorageError::JournalInvalid {
                reason: "a receiving stream must not carry a resume_secret_ref",
            });
        }
        Ok(())
    }
}

/// Atomically writes `journal` to `path`: serialize, write-temp, flush, rename
/// (`docs/14_CODING_STANDARDS.md` §7).
///
/// A crash before the rename leaves any previous file at `path` untouched and valid; a crash
/// after the rename leaves the new journal valid. The temporary file uses a fixed `.tmp` suffix
/// so stale-transfer discovery, which globs only the committed journal name pattern, never treats
/// a leftover partial write as a real journal.
///
/// # Errors
///
/// Returns [`StorageError::JournalInvalid`]-family errors if `journal` fails
/// [`TransferJournalV1::validate`], or [`StorageError::Io`] if the temp write, flush, or rename
/// fails.
pub async fn write_journal_atomic(
    path: &Path,
    journal: &TransferJournalV1,
) -> Result<(), StorageError> {
    journal.validate()?;

    let mut body = Vec::new();
    ciborium::into_writer(journal, &mut body)
        .map_err(|err| StorageError::JournalDecode(err.to_string()))?;
    let checksum: [u8; 32] = Sha256::digest(&body).into();

    let body_len = u32::try_from(body.len()).map_err(|_| StorageError::JournalInvalid {
        reason: "serialized journal body exceeds u32::MAX bytes",
    })?;

    let mut envelope = Vec::with_capacity(4 + 4 + body.len() + 32);
    envelope.extend_from_slice(&JOURNAL_MAGIC);
    envelope.extend_from_slice(&body_len.to_le_bytes());
    envelope.extend_from_slice(&body);
    envelope.extend_from_slice(&checksum);

    let temp_path = temp_path_for(path);
    {
        let mut temp_file = tokio::fs::File::create(&temp_path)
            .await
            .map_err(|source| io_err("create temp journal", &temp_path, source))?;
        temp_file
            .write_all(&envelope)
            .await
            .map_err(|source| io_err("write temp journal", &temp_path, source))?;
        temp_file
            .sync_all()
            .await
            .map_err(|source| io_err("flush temp journal", &temp_path, source))?;
    }
    tokio::fs::rename(&temp_path, path)
        .await
        .map_err(|source| io_err("rename journal into place", path, source))?;

    sync_parent_dir_best_effort(path).await;
    Ok(())
}

/// Reads and validates the journal at `path`.
///
/// # Errors
///
/// Returns [`StorageError::Io`] if the file cannot be read, [`StorageError::JournalTruncated`] or
/// [`StorageError::JournalBadMagic`] if the envelope is malformed,
/// [`StorageError::JournalChecksumMismatch`] if the body was corrupted, and
/// [`StorageError::JournalDecode`] / [`StorageError::JournalUnsupportedVersion`] /
/// [`StorageError::JournalInvalid`] if the decoded value fails validation.
pub async fn read_journal(path: &Path) -> Result<TransferJournalV1, StorageError> {
    let bytes = tokio::fs::read(path)
        .await
        .map_err(|source| io_err("read journal", path, source))?;

    if bytes.len() < 4 + 4 + 32 {
        return Err(StorageError::JournalTruncated);
    }
    let (magic, rest) = bytes.split_at(4);
    if magic != JOURNAL_MAGIC {
        return Err(StorageError::JournalBadMagic);
    }
    let (body_len_bytes, rest) = rest.split_at(4);
    let body_len_array: [u8; 4] = body_len_bytes
        .try_into()
        .map_err(|_| StorageError::JournalTruncated)?;
    let body_len = usize::try_from(u32::from_le_bytes(body_len_array))
        .map_err(|_| StorageError::JournalTruncated)?;
    if rest.len() != body_len + 32 {
        return Err(StorageError::JournalTruncated);
    }
    let (body, checksum_bytes) = rest.split_at(body_len);
    let expected_checksum: [u8; 32] = Sha256::digest(body).into();
    if checksum_bytes != expected_checksum {
        return Err(StorageError::JournalChecksumMismatch);
    }

    let journal: TransferJournalV1 =
        ciborium::from_reader(body).map_err(|err| StorageError::JournalDecode(err.to_string()))?;
    journal.validate()?;
    Ok(journal)
}

fn temp_path_for(path: &Path) -> std::path::PathBuf {
    let mut name = path.file_name().map_or_else(
        || std::ffi::OsString::from("journal"),
        std::ffi::OsStr::to_os_string,
    );
    name.push(".tmp");
    path.with_file_name(name)
}

#[cfg(not(windows))]
async fn sync_parent_dir_best_effort(path: &Path) {
    if let Some(parent) = path.parent() {
        if let Ok(dir) = tokio::fs::File::open(parent).await {
            let _ = dir.sync_all().await;
        }
    }
}

#[cfg(windows)]
#[allow(
    clippy::unused_async,
    reason = "keeps a uniform async signature with the non-windows implementation the caller awaits"
)]
async fn sync_parent_dir_best_effort(_path: &Path) {
    // Windows does not expose a directory-fsync primitive through std/tokio; the atomic rename
    // itself is the durability boundary this platform provides.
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
    use super::{
        BlockIndex, FileFingerprint, StorageError, StreamUuid, TransferJournalV1, read_journal,
        write_journal_atomic,
    };

    fn sample_fingerprint(size: u64) -> FileFingerprint {
        FileFingerprint {
            size,
            modified_unix_seconds: Some(1),
            sample_hash: [7u8; 32],
        }
    }

    /// 10 full 4-byte blocks plus one 2-byte final block: `transformed_len` = 42.
    fn sample_journal() -> TransferJournalV1 {
        TransferJournalV1::new_receiving(
            1_000,
            StreamUuid::new_random(),
            [1u8; 32],
            "example.bin".to_owned(),
            42,
            42,
            4,
            11,
            2,
            sample_fingerprint(42),
            sample_fingerprint(0),
            [2u8; 32],
        )
    }

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[tokio::test]
    async fn round_trips_through_disk() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stream.journal");
        let mut journal = sample_journal();
        journal.record_verified_block(1_001, BlockIndex(0))?;

        write_journal_atomic(&path, &journal).await?;
        let read_back = read_journal(&path).await?;

        assert_eq!(read_back, journal);
        assert_eq!(read_back.verified_transformed_bytes, 4);
        Ok(())
    }

    #[tokio::test]
    async fn stray_temp_file_does_not_shadow_committed_journal() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stream.journal");
        let journal = sample_journal();
        write_journal_atomic(&path, &journal).await?;

        // Simulate a crash between the temp write and the rename: a `.tmp` file with garbage
        // bytes is left next to a previously committed, valid journal.
        let temp_path = super::temp_path_for(&path);
        tokio::fs::write(&temp_path, b"not a valid journal").await?;

        let read_back = read_journal(&path).await?;
        assert_eq!(read_back, journal);
        Ok(())
    }

    #[tokio::test]
    async fn rejects_truncated_file() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stream.journal");
        tokio::fs::write(&path, b"ab").await?;

        let result = read_journal(&path).await;
        assert!(matches!(result, Err(StorageError::JournalTruncated)));
        Ok(())
    }

    #[tokio::test]
    async fn rejects_bad_magic() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stream.journal");
        tokio::fs::write(&path, [0u8; 64]).await?;

        let result = read_journal(&path).await;
        assert!(matches!(result, Err(StorageError::JournalBadMagic)));
        Ok(())
    }

    #[tokio::test]
    async fn rejects_corrupted_checksum() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stream.journal");
        write_journal_atomic(&path, &sample_journal()).await?;

        let mut bytes = tokio::fs::read(&path).await?;
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        tokio::fs::write(&path, &bytes).await?;

        let result = read_journal(&path).await;
        assert!(matches!(result, Err(StorageError::JournalChecksumMismatch)));
        Ok(())
    }

    #[test]
    fn record_verified_block_rejects_out_of_bounds_index() {
        let mut journal = sample_journal();
        let result = journal.record_verified_block(1_001, BlockIndex(11));
        assert!(matches!(result, Err(StorageError::BlockOutOfBounds { .. })));
    }

    #[test]
    fn record_verified_block_is_idempotent_and_accounts_short_final_block() -> TestResult {
        let mut journal = sample_journal();
        for _ in 0..2 {
            journal.record_verified_block(1_001, BlockIndex(10))?;
        }
        assert_eq!(journal.verified_blocks, vec![BlockIndex(10)]);
        assert_eq!(journal.verified_transformed_bytes, 2);
        assert!(!journal.is_complete());
        Ok(())
    }

    #[test]
    fn validate_rejects_path_separator_in_name() {
        let mut journal = sample_journal();
        journal.sanitized_name = "sub/dir.bin".to_owned();
        let result = journal.validate();
        assert!(matches!(result, Err(StorageError::JournalInvalid { .. })));
    }
}

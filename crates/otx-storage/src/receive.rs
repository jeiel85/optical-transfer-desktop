//! Receiver-side partial file and journal storage boundary
//! (`docs/15_API_CONTRACTS.md` §8, `docs/02_SYSTEM_ARCHITECTURE.md` §2.9).

use std::path::{Path, PathBuf};

use otx_protocol::{BlockIndex, StreamUuid};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, SeekFrom};

use crate::CollisionPolicy;
use crate::error::StorageError;
use crate::fingerprint::FileFingerprint;
use crate::journal::{TransferJournalV1, write_journal_atomic};

/// Partial-file name prefix (`docs/05_SECURITY_THREAT_MODEL.md` §8.2).
pub const PARTIAL_PREFIX: &str = ".otx-part-";
/// Journal file name prefix, colocated with the partial file it describes.
pub const JOURNAL_PREFIX: &str = ".otx-journal-";
/// Byte length of a streaming read chunk used by [`sha256_file`].
const COMMIT_READ_CHUNK: usize = 64 * 1024;

/// Path of the partial file for `stream_uuid` under `dir`.
#[must_use]
pub fn partial_path_for(dir: &Path, stream_uuid: StreamUuid) -> PathBuf {
    dir.join(format!("{PARTIAL_PREFIX}{stream_uuid}"))
}

/// Path of the journal file for `stream_uuid` under `dir`.
#[must_use]
pub fn journal_path_for(dir: &Path, stream_uuid: StreamUuid) -> PathBuf {
    dir.join(format!("{JOURNAL_PREFIX}{stream_uuid}"))
}

/// Maximum leaf name length in bytes (`docs/19_PAYLOAD_SCHEMAS.md` §9: sanitized display names
/// are bounded to 255 UTF-8 bytes).
const MAX_NAME_BYTES: usize = 255;

/// Windows reserved device names, compared case-insensitively against the name's stem (the part
/// before its first `.`), per `docs/05_SECURITY_THREAT_MODEL.md` §8.1: "Windows reserved device
/// names" must be rejected even with an extension (`CON.txt` is still reserved).
const WINDOWS_RESERVED_STEMS: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Rejects a name that is not a single, safe path component.
///
/// `docs/05_SECURITY_THREAT_MODEL.md` §8.1: path traversal, absolute paths, drive/UNC prefixes,
/// Windows reserved device names, unsafe trailing dots/spaces, control characters,
/// alternate-data-stream separators, empty names, and names exceeding the configured byte limit.
/// It exists so this crate never builds a path from an unchecked name.
///
/// # Errors
///
/// Returns [`StorageError::UnsafeName`] naming the first violated rule.
pub fn validate_leaf_filename(name: &str) -> Result<(), StorageError> {
    if name.is_empty() || name == "." || name == ".." {
        return Err(StorageError::UnsafeName {
            reason: "name is empty or a directory reference",
        });
    }
    if name.len() > MAX_NAME_BYTES {
        return Err(StorageError::UnsafeName {
            reason: "name exceeds the configured byte limit",
        });
    }
    if name.contains(['/', '\\']) {
        return Err(StorageError::UnsafeName {
            reason: "name contains a path separator",
        });
    }
    if name.contains(':') {
        return Err(StorageError::UnsafeName {
            reason: "name contains a drive-letter or alternate-data-stream separator",
        });
    }
    if name.chars().any(char::is_control) {
        return Err(StorageError::UnsafeName {
            reason: "name contains a control character",
        });
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(StorageError::UnsafeName {
            reason: "name has an unsafe trailing dot or space",
        });
    }
    let stem = name.split('.').next().unwrap_or(name);
    if WINDOWS_RESERVED_STEMS
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
    {
        return Err(StorageError::UnsafeName {
            reason: "name is a Windows reserved device name",
        });
    }
    if Path::new(name).components().count() != 1 {
        return Err(StorageError::UnsafeName {
            reason: "name is not a single path component",
        });
    }
    Ok(())
}

/// A receiver-accepted file, ready for [`ReceiveStorage::prepare`].
pub struct AcceptedFile {
    /// Directory the partial file and journal are written under.
    pub destination_dir: PathBuf,
    /// Stable identity of the stream being accepted.
    pub stream_uuid: StreamUuid,
    /// Sanitized leaf name to use for the final committed file.
    pub sanitized_name: String,
    /// SHA-256 of the accepted manifest.
    pub manifest_hash: [u8; 32],
    /// Original (pre-transform) file length in bytes.
    pub original_len: u64,
    /// Transformed (on-wire) stream length in bytes.
    pub transformed_len: u64,
    /// Logical length of every block except the final one.
    pub block_size: u32,
    /// Total number of blocks in the transformed stream.
    pub block_count: u32,
    /// Logical length of the final block.
    pub final_block_len: u32,
    /// `SHA-256(resume_capability)` bound to this stream.
    pub resume_capability_hash: [u8; 32],
    /// Acceptance time as Unix milliseconds, used as the journal's initial timestamp.
    pub accepted_at_unix_ms: i64,
}

/// A prepared, uncommitted partial file plus its paired journal.
#[derive(Debug, Clone)]
pub struct PartialFile {
    /// Stable identity of the stream this partial file belongs to.
    pub stream_uuid: StreamUuid,
    /// Path of the `.otx-part-<uuid>` partial file.
    pub partial_path: PathBuf,
    /// Path of the paired `.otx-journal-<uuid>` journal file.
    pub journal_path: PathBuf,
    /// Logical length of every block except the final one, cached from the journal.
    pub block_size: u32,
}

/// Alias matching the `ResumeJournal` name used in `docs/15_API_CONTRACTS.md` §8; the concrete
/// type is [`TransferJournalV1`] (`docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §10).
pub type ResumeJournal = TransferJournalV1;

/// Digests to verify a partial file against before [`ReceiveStorage::commit`] renames it.
///
/// `commit` verifies `transformed_sha256`/`transformed_len` directly against the partial file's
/// bytes on disk. Full `original_sha256` verification after decompression is Goal 6 scope; until
/// then this GOAL only supports streams where the transformed and original stream are identical.
pub struct VerifiedFile {
    /// SHA-256 of the original (pre-transform) file, as claimed by `FIN`.
    pub original_sha256: [u8; 32],
    /// SHA-256 of the transformed stream; verified directly against partial-file bytes.
    pub transformed_sha256: [u8; 32],
    /// Original (pre-transform) file length in bytes, as claimed by `FIN`.
    pub original_len: u64,
    /// Transformed (on-wire) stream length in bytes; verified directly against partial-file
    /// bytes.
    pub transformed_len: u64,
    /// Sanitized leaf name to commit the file under.
    pub final_display_name: String,
    /// How to resolve a name collision at the destination.
    pub collision_policy: CollisionPolicy,
}

/// A file successfully renamed into its committed destination path.
#[derive(Debug, Clone)]
pub struct CommittedFile {
    /// Final path the file was renamed to.
    pub final_path: PathBuf,
}

/// What to do with an aborted partial file and journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbortPolicy {
    /// Delete the partial file and journal immediately (e.g. user cancel or reject).
    DeleteImmediately,
    /// Keep both for a possible future resume.
    KeepForResume,
}

/// Receiver-side storage boundary (`docs/15_API_CONTRACTS.md` §8).
#[async_trait::async_trait]
pub trait ReceiveStorage: Send + Sync {
    /// Creates a new empty partial file and its initial journal for `offer`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::UnsafeName`] if `offer.sanitized_name` is unsafe, or
    /// [`StorageError::JournalInvalid`] if a journal already exists for this stream (resume
    /// through [`crate::resume::reconcile_offer_entry`] instead of calling `prepare` again).
    async fn prepare(&self, offer: &AcceptedFile) -> Result<PartialFile, StorageError>;

    /// Writes one verified block's bytes at its logical offset within the partial file.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Io`] on write failure.
    async fn write_block(
        &self,
        partial: &PartialFile,
        index: BlockIndex,
        bytes: &[u8],
    ) -> Result<(), StorageError>;

    /// Durably persists `journal` (`docs/14_CODING_STANDARDS.md` §7).
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::JournalInvalid`]-family or [`StorageError::Io`] errors from
    /// [`write_journal_atomic`].
    async fn checkpoint(
        &self,
        partial: &PartialFile,
        journal: &ResumeJournal,
    ) -> Result<(), StorageError>;

    /// Verifies `verification` against the partial file's actual bytes and, only on success,
    /// atomically renames it into its final destination and removes the journal.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::DigestMismatch`] if the partial file's bytes do not match
    /// `verification`, [`StorageError::UnsafeName`] for an unsafe final name, or
    /// [`StorageError::DestinationCollision`] / [`StorageError::Io`] otherwise.
    async fn commit(
        &self,
        partial: PartialFile,
        verification: VerifiedFile,
    ) -> Result<CommittedFile, StorageError>;

    /// Disposes of an incomplete transfer per `policy`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Io`] only for failures other than "already gone".
    async fn abort(&self, partial: PartialFile, policy: AbortPolicy) -> Result<(), StorageError>;
}

/// Filesystem-backed [`ReceiveStorage`].
#[derive(Debug, Default)]
pub struct FilesystemReceiveStorage;

impl FilesystemReceiveStorage {
    /// Creates a new filesystem-backed [`ReceiveStorage`].
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

#[async_trait::async_trait]
impl ReceiveStorage for FilesystemReceiveStorage {
    async fn prepare(&self, offer: &AcceptedFile) -> Result<PartialFile, StorageError> {
        validate_leaf_filename(&offer.sanitized_name)?;
        let partial_path = partial_path_for(&offer.destination_dir, offer.stream_uuid);
        let journal_path = journal_path_for(&offer.destination_dir, offer.stream_uuid);

        if tokio::fs::try_exists(&journal_path).await.unwrap_or(false) {
            return Err(StorageError::JournalInvalid {
                reason: "a journal already exists for this stream; resume via reconcile_offer_entry instead of prepare",
            });
        }

        tokio::fs::File::create(&partial_path)
            .await
            .map_err(|source| io_err("create partial file", &partial_path, source))?;
        let partial_fingerprint = FileFingerprint::compute(&partial_path).await?;

        let journal = TransferJournalV1::new_receiving(
            offer.accepted_at_unix_ms,
            offer.stream_uuid,
            offer.manifest_hash,
            offer.sanitized_name.clone(),
            offer.original_len,
            offer.transformed_len,
            offer.block_size,
            offer.block_count,
            offer.final_block_len,
            FileFingerprint::unknown(),
            partial_fingerprint,
            offer.resume_capability_hash,
        );
        write_journal_atomic(&journal_path, &journal).await?;

        Ok(PartialFile {
            stream_uuid: offer.stream_uuid,
            partial_path,
            journal_path,
            block_size: offer.block_size,
        })
    }

    async fn write_block(
        &self,
        partial: &PartialFile,
        index: BlockIndex,
        bytes: &[u8],
    ) -> Result<(), StorageError> {
        let offset = u64::from(index.0)
            .checked_mul(u64::from(partial.block_size))
            .ok_or(StorageError::JournalInvalid {
                reason: "block byte offset overflows u64",
            })?;
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .open(&partial.partial_path)
            .await
            .map_err(|source| io_err("open partial file", &partial.partial_path, source))?;
        file.seek(SeekFrom::Start(offset))
            .await
            .map_err(|source| io_err("seek partial file", &partial.partial_path, source))?;
        file.write_all(bytes)
            .await
            .map_err(|source| io_err("write block", &partial.partial_path, source))?;
        // Data-only sync: bytes must be durable before a block is ever marked verified
        // (`docs/14` §7); file metadata durability is not required at this granularity.
        file.sync_data()
            .await
            .map_err(|source| io_err("flush block", &partial.partial_path, source))?;
        Ok(())
    }

    async fn checkpoint(
        &self,
        partial: &PartialFile,
        journal: &ResumeJournal,
    ) -> Result<(), StorageError> {
        write_journal_atomic(&partial.journal_path, journal).await
    }

    async fn commit(
        &self,
        partial: PartialFile,
        verification: VerifiedFile,
    ) -> Result<CommittedFile, StorageError> {
        let (actual_hash, actual_len) = sha256_file(&partial.partial_path).await?;
        if actual_len != verification.transformed_len
            || actual_hash != verification.transformed_sha256
        {
            return Err(StorageError::DigestMismatch);
        }
        validate_leaf_filename(&verification.final_display_name)?;

        let dest_dir = partial
            .partial_path
            .parent()
            .ok_or(StorageError::UnsafeName {
                reason: "partial path has no parent directory",
            })?;
        let final_path = resolve_collision(
            dest_dir,
            &verification.final_display_name,
            verification.collision_policy,
        )
        .await?;

        tokio::fs::rename(&partial.partial_path, &final_path)
            .await
            .map_err(|source| io_err("commit rename", &final_path, source))?;
        // Best effort: the file is already safely committed even if journal cleanup fails.
        let _ = tokio::fs::remove_file(&partial.journal_path).await;

        Ok(CommittedFile { final_path })
    }

    async fn abort(&self, partial: PartialFile, policy: AbortPolicy) -> Result<(), StorageError> {
        if policy == AbortPolicy::DeleteImmediately {
            let _ = tokio::fs::remove_file(&partial.partial_path).await;
            let _ = tokio::fs::remove_file(&partial.journal_path).await;
        }
        Ok(())
    }
}

/// Streams `path` in bounded-size chunks and returns `(SHA-256, length)` without buffering the
/// whole file in memory (`docs/14_CODING_STANDARDS.md` §11).
///
/// # Errors
/// Returns [`StorageError::Io`] if the file cannot be opened or read.
pub async fn sha256_file(path: &Path) -> Result<([u8; 32], u64), StorageError> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|source| io_err("open for digest", path, source))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; COMMIT_READ_CHUNK];
    let mut total: u64 = 0;
    loop {
        let read = file
            .read(&mut buf)
            .await
            .map_err(|source| io_err("read for digest", path, source))?;
        if read == 0 {
            break;
        }
        // `AsyncReadExt::read` guarantees `read <= buf.len()`; slicing here (rather than a
        // silently-lossy `.get(..read)` fallback) means a violated contract fails loudly instead
        // of hashing the wrong bytes.
        #[allow(
            clippy::indexing_slicing,
            reason = "read <= buf.len() is guaranteed by the AsyncRead contract"
        )]
        hasher.update(&buf[..read]);
        total = total.saturating_add(read as u64);
    }
    Ok((hasher.finalize().into(), total))
}

async fn resolve_collision(
    dir: &Path,
    display_name: &str,
    policy: CollisionPolicy,
) -> Result<PathBuf, StorageError> {
    let candidate = dir.join(display_name);
    match policy {
        CollisionPolicy::ReplaceAfterConfirmation => Ok(candidate),
        CollisionPolicy::Reject => {
            if tokio::fs::try_exists(&candidate).await.unwrap_or(false) {
                return Err(StorageError::DestinationCollision {
                    reason: "destination file already exists",
                });
            }
            Ok(candidate)
        }
        CollisionPolicy::Rename => {
            if !tokio::fs::try_exists(&candidate).await.unwrap_or(false) {
                return Ok(candidate);
            }
            let stem = Path::new(display_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(display_name);
            let extension = Path::new(display_name).extension().and_then(|s| s.to_str());
            for suffix in 1..=9999u32 {
                let renamed = extension.map_or_else(
                    || format!("{stem} ({suffix})"),
                    |ext| format!("{stem} ({suffix}).{ext}"),
                );
                let attempt = dir.join(&renamed);
                if !tokio::fs::try_exists(&attempt).await.unwrap_or(false) {
                    return Ok(attempt);
                }
            }
            Err(StorageError::DestinationCollision {
                reason: "exhausted rename collision attempts",
            })
        }
    }
}

fn io_err(operation: &'static str, path: &Path, source: std::io::Error) -> StorageError {
    StorageError::Io {
        operation,
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::{
        AbortPolicy, AcceptedFile, FilesystemReceiveStorage, ReceiveStorage, VerifiedFile,
        validate_leaf_filename,
    };
    use crate::CollisionPolicy;
    use crate::error::StorageError;
    use otx_protocol::{BlockIndex, StreamUuid};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn accepted_file(destination_dir: std::path::PathBuf) -> AcceptedFile {
        AcceptedFile {
            destination_dir,
            stream_uuid: StreamUuid::new_random(),
            sanitized_name: "example.bin".to_owned(),
            manifest_hash: [1u8; 32],
            original_len: 10,
            transformed_len: 10,
            block_size: 4,
            block_count: 3,
            final_block_len: 2,
            resume_capability_hash: [2u8; 32],
            accepted_at_unix_ms: 1_000,
        }
    }

    #[tokio::test]
    async fn prepare_write_commit_round_trips_full_file() -> TestResult {
        let dir = tempfile::tempdir()?;
        let storage = FilesystemReceiveStorage::new();
        let offer = accepted_file(dir.path().to_path_buf());
        let partial = storage.prepare(&offer).await?;

        let blocks: [&[u8]; 3] = [b"abcd", b"efgh", b"ij"];
        for (i, block) in blocks.iter().enumerate() {
            storage
                .write_block(&partial, BlockIndex(u32::try_from(i)?), block)
                .await?;
        }

        let full_content: Vec<u8> = blocks.concat();
        let digest: [u8; 32] = Sha256::digest(&full_content).into();
        let verification = VerifiedFile {
            original_sha256: digest,
            transformed_sha256: digest,
            original_len: 10,
            transformed_len: 10,
            final_display_name: "example.bin".to_owned(),
            collision_policy: CollisionPolicy::Reject,
        };
        let committed = storage.commit(partial, verification).await?;

        let on_disk = tokio::fs::read(&committed.final_path).await?;
        assert_eq!(on_disk, full_content);
        assert!(!tokio::fs::try_exists(dir.path().join(".otx-journal-doesnotmatter")).await?);
        Ok(())
    }

    #[tokio::test]
    async fn commit_rejects_digest_mismatch() -> TestResult {
        let dir = tempfile::tempdir()?;
        let storage = FilesystemReceiveStorage::new();
        let offer = accepted_file(dir.path().to_path_buf());
        let partial = storage.prepare(&offer).await?;
        storage
            .write_block(&partial, BlockIndex(0), b"abcd")
            .await?;
        storage
            .write_block(&partial, BlockIndex(1), b"efgh")
            .await?;
        storage.write_block(&partial, BlockIndex(2), b"ij").await?;

        let verification = VerifiedFile {
            original_sha256: [0u8; 32],
            transformed_sha256: [0u8; 32], // wrong on purpose
            original_len: 10,
            transformed_len: 10,
            final_display_name: "example.bin".to_owned(),
            collision_policy: CollisionPolicy::Reject,
        };
        let result = storage.commit(partial, verification).await;
        assert!(matches!(result, Err(StorageError::DigestMismatch)));
        Ok(())
    }

    #[tokio::test]
    async fn prepare_refuses_when_journal_already_exists() -> TestResult {
        let dir = tempfile::tempdir()?;
        let storage = FilesystemReceiveStorage::new();
        let offer = accepted_file(dir.path().to_path_buf());
        let _first = storage.prepare(&offer).await?;

        let result = storage.prepare(&offer).await;
        assert!(matches!(result, Err(StorageError::JournalInvalid { .. })));
        Ok(())
    }

    #[tokio::test]
    async fn abort_delete_immediately_removes_files_keep_for_resume_does_not() -> TestResult {
        let dir = tempfile::tempdir()?;
        let storage = FilesystemReceiveStorage::new();

        let offer_a = accepted_file(dir.path().to_path_buf());
        let partial_a = storage.prepare(&offer_a).await?;
        let (partial_path_a, journal_path_a) = (
            partial_a.partial_path.clone(),
            partial_a.journal_path.clone(),
        );
        storage
            .abort(partial_a, AbortPolicy::DeleteImmediately)
            .await?;
        assert!(!tokio::fs::try_exists(&partial_path_a).await?);
        assert!(!tokio::fs::try_exists(&journal_path_a).await?);

        let offer_b = accepted_file(dir.path().to_path_buf());
        let partial_b = storage.prepare(&offer_b).await?;
        let (partial_path_b, journal_path_b) = (
            partial_b.partial_path.clone(),
            partial_b.journal_path.clone(),
        );
        storage.abort(partial_b, AbortPolicy::KeepForResume).await?;
        assert!(tokio::fs::try_exists(&partial_path_b).await?);
        assert!(tokio::fs::try_exists(&journal_path_b).await?);
        Ok(())
    }

    #[test]
    fn validate_leaf_filename_rejects_traversal_and_separators() {
        for bad in ["", ".", "..", "a/b", "a\\b", "..\\secret"] {
            assert!(
                validate_leaf_filename(bad).is_err(),
                "expected {bad:?} to be rejected"
            );
        }
        assert!(validate_leaf_filename("ok-name.bin").is_ok());
    }

    /// `docs/05_SECURITY_THREAT_MODEL.md` §8.1 adversarial corpus: every category of unsafe name
    /// that section names must be rejected (`docs/08_IMPLEMENTATION_GOALS.md` Goal 5 exit gate:
    /// "path traversal corpus is rejected").
    #[test]
    fn path_traversal_and_unsafe_name_corpus_is_rejected() {
        let bad_names = [
            // `..` path components and traversal.
            "..",
            "../secret",
            "..\\secret",
            "a/../b",
            "....//....//etc/passwd",
            // Absolute paths, drive prefixes, and UNC roots.
            "/etc/passwd",
            "\\Windows\\System32",
            "C:\\Windows\\System32",
            "C:file.txt",
            "\\\\server\\share\\file.txt",
            // Windows reserved device names, with and without an extension, case-insensitive.
            "CON",
            "con",
            "CON.txt",
            "PRN",
            "AUX",
            "NUL",
            "COM1",
            "com3.log",
            "LPT1",
            "lpt9.bin",
            // Trailing dots/spaces.
            "trailing-dot.",
            "trailing-space ",
            "name..",
            // Control characters.
            "bad\0name",
            "bad\u{7}name",
            "line\nbreak",
            // Alternate-data-stream separators / drive-letter colon.
            "name.txt:hidden",
            "name.txt:hidden:$DATA",
            // Empty and directory references.
            "",
            ".",
            "..",
            // Over-length name.
            &"a".repeat(256),
        ];
        for name in bad_names {
            assert!(
                validate_leaf_filename(name).is_err(),
                "expected {name:?} to be rejected"
            );
        }

        let good_names = [
            "ok-name.bin",
            "report.final.csv",
            "photo_2026-07-14.jpg",
            &"a".repeat(255),
        ];
        for name in good_names {
            assert!(
                validate_leaf_filename(name).is_ok(),
                "expected {name:?} to be accepted"
            );
        }
    }

    #[tokio::test]
    async fn collision_policy_rename_finds_a_free_name() -> TestResult {
        let dir = tempfile::tempdir()?;
        tokio::fs::write(dir.path().join("dup.bin"), b"existing").await?;

        let resolved =
            super::resolve_collision(dir.path(), "dup.bin", CollisionPolicy::Rename).await?;
        assert_eq!(
            resolved.file_name().and_then(|n| n.to_str()),
            Some("dup (1).bin")
        );
        Ok(())
    }

    #[tokio::test]
    async fn collision_policy_reject_errors_on_existing_file() -> TestResult {
        let dir = tempfile::tempdir()?;
        tokio::fs::write(dir.path().join("dup.bin"), b"existing").await?;

        let result = super::resolve_collision(dir.path(), "dup.bin", CollisionPolicy::Reject).await;
        assert!(matches!(
            result,
            Err(StorageError::DestinationCollision { .. })
        ));
        Ok(())
    }
}

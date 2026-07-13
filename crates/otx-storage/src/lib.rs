//! Safe partial files, versioned crash-safe journals, digest verification, and atomic commit.
//!
//! Includes a Windows DPAPI-backed `ResumeSecretStore` adapter for restart-resume bearer
//! credentials (docs/03 §16.1, docs/06 §11) and pure reconciliation helpers for the
//! `RESUME_OFFER`/`RESUME_ACCEPT` handshake (docs/03 §16.2-16.3).

use std::io::{Read, Seek, SeekFrom, Write as _};
use std::path::{Path, PathBuf};

use otx_crypto::ResumeCapability;
use otx_protocol::{
    BlockRange, ResumeDecision, ResumeDecisionKind, ResumeOfferEntry, ResumeOperation,
};
use sha2::{Digest, Sha256};

/// Collision policy selected before receive starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollisionPolicy {
    Rename,
    Reject,
    ReplaceAfterConfirmation,
}

/// Errors returned by storage operations.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("I/O error during {operation} on {path}: {source}")]
    Io {
        operation: &'static str,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("journal CBOR encoding failed")]
    JournalEncode,
    #[error("journal is corrupt or not valid CBOR")]
    JournalCorrupt,
    #[error("journal format_version {0} is not supported by this build")]
    UnsupportedJournalVersion(u32),
    #[error("DPAPI security operation failed")]
    DpapiError,
    #[error("no protected secret store is available on this platform; restart resume is refused")]
    SecretStoreUnavailable,
    #[error("secret reference not found")]
    SecretNotFound,
    #[error("refused to operate outside the owned transfers root")]
    PathNotOwned,
}

impl StorageError {
    fn io(operation: &'static str, path: &Path, source: std::io::Error) -> Self {
        Self::Io {
            operation,
            path: path.to_path_buf(),
            source,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// File fingerprinting
// ---------------------------------------------------------------------------------------------

/// Bounded-cost fingerprint used to detect source/partial-file modification (docs/06 §10,
/// `schemas/resume-journal.schema.json` `fileFingerprint`).
///
/// `sample_hash` is not a full-file digest: for files larger than
/// `2 * FINGERPRINT_SAMPLE_BYTES` it hashes only the first and last
/// `FINGERPRINT_SAMPLE_BYTES` plus the length, keeping fingerprinting cost bounded for very
/// large transfers. This is a change-detection signal, not an integrity proof; final content
/// integrity is always established separately by the manifest's full SHA-256 digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileFingerprint {
    pub size: u64,
    pub modified_unix_seconds: Option<i64>,
    pub sample_hash: [u8; 32],
}

/// Bytes sampled from the head and tail of a large file for [`compute_file_fingerprint`].
const FINGERPRINT_SAMPLE_BYTES: u64 = 1 << 20;

/// Computes a [`FileFingerprint`] for the file at `path`.
///
/// # Errors
///
/// Returns [`StorageError::Io`] if the file cannot be opened, statted, or read.
pub fn compute_file_fingerprint(path: &Path) -> Result<FileFingerprint, StorageError> {
    let metadata = std::fs::metadata(path).map_err(|e| StorageError::io("stat", path, e))?;
    let size = metadata.len();
    let modified_unix_seconds = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_secs()).ok());

    let mut file = std::fs::File::open(path).map_err(|e| StorageError::io("open", path, e))?;
    let mut hasher = Sha256::new();
    hasher.update(size.to_be_bytes());

    if size <= FINGERPRINT_SAMPLE_BYTES.saturating_mul(2) {
        let mut buf = Vec::new();
        file.read_to_end(&mut buf)
            .map_err(|e| StorageError::io("read", path, e))?;
        hasher.update(&buf);
    } else {
        let sample_len = usize::try_from(FINGERPRINT_SAMPLE_BYTES).unwrap_or(usize::MAX);

        let mut head = vec![0u8; sample_len];
        file.read_exact(&mut head)
            .map_err(|e| StorageError::io("read head", path, e))?;
        hasher.update(&head);

        let tail_offset = i64::try_from(FINGERPRINT_SAMPLE_BYTES).unwrap_or(i64::MAX);
        file.seek(SeekFrom::End(-tail_offset))
            .map_err(|e| StorageError::io("seek tail", path, e))?;
        let mut tail = vec![0u8; sample_len];
        file.read_exact(&mut tail)
            .map_err(|e| StorageError::io("read tail", path, e))?;
        hasher.update(&tail);
    }

    let digest = hasher.finalize();
    let mut sample_hash = [0u8; 32];
    sample_hash.copy_from_slice(&digest);

    Ok(FileFingerprint {
        size,
        modified_unix_seconds,
        sample_hash,
    })
}

fn fingerprint_to_value(fp: &FileFingerprint) -> ciborium::value::Value {
    use ciborium::value::Value;
    let mut map = vec![
        (Value::Integer(1.into()), Value::Integer(fp.size.into())),
        (
            Value::Integer(3.into()),
            Value::Bytes(fp.sample_hash.to_vec()),
        ),
    ];
    if let Some(m) = fp.modified_unix_seconds {
        map.push((Value::Integer(2.into()), Value::Integer(m.into())));
    }
    Value::Map(map)
}

fn fingerprint_from_value(v: ciborium::value::Value) -> Result<FileFingerprint, StorageError> {
    use ciborium::value::Value;
    let Value::Map(map) = v else {
        return Err(StorageError::JournalCorrupt);
    };
    let mut size = None;
    let mut modified_unix_seconds = None;
    let mut sample_hash = None;
    for (k, v) in map {
        let Value::Integer(key) = k else {
            return Err(StorageError::JournalCorrupt);
        };
        match i128::from(key) {
            1 => {
                let Value::Integer(val) = v else {
                    return Err(StorageError::JournalCorrupt);
                };
                size = Some(u64::try_from(val).map_err(|_| StorageError::JournalCorrupt)?);
            }
            2 => {
                let Value::Integer(val) = v else {
                    return Err(StorageError::JournalCorrupt);
                };
                modified_unix_seconds =
                    Some(i64::try_from(val).map_err(|_| StorageError::JournalCorrupt)?);
            }
            3 => {
                let Value::Bytes(b) = v else {
                    return Err(StorageError::JournalCorrupt);
                };
                let arr: [u8; 32] = b.try_into().map_err(|_| StorageError::JournalCorrupt)?;
                sample_hash = Some(arr);
            }
            _ => {}
        }
    }
    Ok(FileFingerprint {
        size: size.ok_or(StorageError::JournalCorrupt)?,
        modified_unix_seconds,
        sample_hash: sample_hash.ok_or(StorageError::JournalCorrupt)?,
    })
}

// ---------------------------------------------------------------------------------------------
// Versioned journal
// ---------------------------------------------------------------------------------------------

/// Current on-disk journal format. Reading a journal with any other `format_version` is refused
/// rather than guessed-parsed (checklist: "journal format version과 migration 정책을 구현한다").
pub const JOURNAL_FORMAT_VERSION: u32 = 1;

/// A versioned, crash-safe per-stream resume journal (docs/06 §10,
/// `schemas/resume-journal.schema.json`).
///
/// Field shape follows the JSON reference schema plus `verified_transformed_bytes`, which
/// docs/06 §10's `JournalFileEntry` model requires for `RESUME_ACCEPT` reconciliation
/// (docs/19 §20 key 4) and the flatter JSON reference does not carry; see the schema file's own
/// "equivalent constraints, not identical fields" disclaimer.
///
/// Never holds a session traffic key, ephemeral private key, or raw resume capability: only
/// `resume_capability_hash` and (sender-side) an opaque `resume_secret_ref` into a
/// [`ResumeSecretStore`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferJournalV1 {
    pub journal_id: uuid::Uuid,
    pub created_at_unix_ms: i64,
    pub updated_at_unix_ms: i64,
    pub manifest_hash: [u8; 32],
    pub source_fingerprint: FileFingerprint,
    pub partial_fingerprint: FileFingerprint,
    pub verified_blocks: Vec<u32>,
    pub verified_transformed_bytes: u64,
    pub resume_capability_hash: [u8; 32],
    pub resume_secret_ref: Option<String>,
}

impl TransferJournalV1 {
    /// Serializes to deterministic CBOR.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::JournalEncode`] if CBOR encoding fails.
    pub fn to_cbor(&self) -> Result<Vec<u8>, StorageError> {
        use ciborium::value::Value;
        let mut verified_blocks = self.verified_blocks.clone();
        verified_blocks.sort_unstable();
        verified_blocks.dedup();

        let mut map = vec![
            (
                Value::Integer(1.into()),
                Value::Integer(JOURNAL_FORMAT_VERSION.into()),
            ),
            (
                Value::Integer(2.into()),
                Value::Bytes(self.journal_id.as_bytes().to_vec()),
            ),
            (
                Value::Integer(3.into()),
                Value::Integer(self.created_at_unix_ms.into()),
            ),
            (
                Value::Integer(4.into()),
                Value::Integer(self.updated_at_unix_ms.into()),
            ),
            (
                Value::Integer(5.into()),
                Value::Bytes(self.manifest_hash.to_vec()),
            ),
            (
                Value::Integer(6.into()),
                fingerprint_to_value(&self.source_fingerprint),
            ),
            (
                Value::Integer(7.into()),
                fingerprint_to_value(&self.partial_fingerprint),
            ),
            (
                Value::Integer(8.into()),
                Value::Array(
                    verified_blocks
                        .iter()
                        .map(|&b| Value::Integer(b.into()))
                        .collect(),
                ),
            ),
            (
                Value::Integer(9.into()),
                Value::Integer(self.verified_transformed_bytes.into()),
            ),
            (
                Value::Integer(10.into()),
                Value::Bytes(self.resume_capability_hash.to_vec()),
            ),
        ];
        if let Some(ref reference) = self.resume_secret_ref {
            map.push((Value::Integer(11.into()), Value::Text(reference.clone())));
        }

        let mut buf = Vec::new();
        ciborium::into_writer(&Value::Map(map), &mut buf)
            .map_err(|_| StorageError::JournalEncode)?;
        Ok(buf)
    }

    /// Deserializes from CBOR previously produced by [`TransferJournalV1::to_cbor`].
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::JournalCorrupt`] for malformed CBOR or a missing required field,
    /// and [`StorageError::UnsupportedJournalVersion`] if `format_version` is not
    /// [`JOURNAL_FORMAT_VERSION`].
    pub fn from_cbor(bytes: &[u8]) -> Result<Self, StorageError> {
        use ciborium::value::Value;
        let val: Value = ciborium::from_reader(bytes).map_err(|_| StorageError::JournalCorrupt)?;
        let Value::Map(map) = val else {
            return Err(StorageError::JournalCorrupt);
        };

        let mut format_version = None;
        let mut journal_id = None;
        let mut created_at_unix_ms = None;
        let mut updated_at_unix_ms = None;
        let mut manifest_hash = None;
        let mut source_fingerprint = None;
        let mut partial_fingerprint = None;
        let mut verified_blocks = None;
        let mut verified_transformed_bytes = None;
        let mut resume_capability_hash = None;
        let mut resume_secret_ref = None;

        for (k, v) in map {
            let Value::Integer(key) = k else {
                return Err(StorageError::JournalCorrupt);
            };
            match i128::from(key) {
                1 => {
                    let Value::Integer(val) = v else {
                        return Err(StorageError::JournalCorrupt);
                    };
                    format_version =
                        Some(u32::try_from(val).map_err(|_| StorageError::JournalCorrupt)?);
                }
                2 => {
                    let Value::Bytes(b) = v else {
                        return Err(StorageError::JournalCorrupt);
                    };
                    let arr: [u8; 16] = b.try_into().map_err(|_| StorageError::JournalCorrupt)?;
                    journal_id = Some(uuid::Uuid::from_bytes(arr));
                }
                3 => {
                    let Value::Integer(val) = v else {
                        return Err(StorageError::JournalCorrupt);
                    };
                    created_at_unix_ms =
                        Some(i64::try_from(val).map_err(|_| StorageError::JournalCorrupt)?);
                }
                4 => {
                    let Value::Integer(val) = v else {
                        return Err(StorageError::JournalCorrupt);
                    };
                    updated_at_unix_ms =
                        Some(i64::try_from(val).map_err(|_| StorageError::JournalCorrupt)?);
                }
                5 => {
                    let Value::Bytes(b) = v else {
                        return Err(StorageError::JournalCorrupt);
                    };
                    manifest_hash =
                        Some(<[u8; 32]>::try_from(b).map_err(|_| StorageError::JournalCorrupt)?);
                }
                6 => source_fingerprint = Some(fingerprint_from_value(v)?),
                7 => partial_fingerprint = Some(fingerprint_from_value(v)?),
                8 => {
                    let Value::Array(arr) = v else {
                        return Err(StorageError::JournalCorrupt);
                    };
                    if arr.len() > 16_777_216 {
                        return Err(StorageError::JournalCorrupt);
                    }
                    let mut blocks = Vec::with_capacity(arr.len());
                    for item in arr {
                        let Value::Integer(val) = item else {
                            return Err(StorageError::JournalCorrupt);
                        };
                        blocks.push(u32::try_from(val).map_err(|_| StorageError::JournalCorrupt)?);
                    }
                    blocks.sort_unstable();
                    blocks.dedup();
                    verified_blocks = Some(blocks);
                }
                9 => {
                    let Value::Integer(val) = v else {
                        return Err(StorageError::JournalCorrupt);
                    };
                    verified_transformed_bytes =
                        Some(u64::try_from(val).map_err(|_| StorageError::JournalCorrupt)?);
                }
                10 => {
                    let Value::Bytes(b) = v else {
                        return Err(StorageError::JournalCorrupt);
                    };
                    resume_capability_hash =
                        Some(<[u8; 32]>::try_from(b).map_err(|_| StorageError::JournalCorrupt)?);
                }
                11 => {
                    let Value::Text(t) = v else {
                        return Err(StorageError::JournalCorrupt);
                    };
                    resume_secret_ref = Some(t);
                }
                _ => {}
            }
        }

        let format_version = format_version.ok_or(StorageError::JournalCorrupt)?;
        if format_version != JOURNAL_FORMAT_VERSION {
            return Err(StorageError::UnsupportedJournalVersion(format_version));
        }

        Ok(Self {
            journal_id: journal_id.ok_or(StorageError::JournalCorrupt)?,
            created_at_unix_ms: created_at_unix_ms.ok_or(StorageError::JournalCorrupt)?,
            updated_at_unix_ms: updated_at_unix_ms.ok_or(StorageError::JournalCorrupt)?,
            manifest_hash: manifest_hash.ok_or(StorageError::JournalCorrupt)?,
            source_fingerprint: source_fingerprint.ok_or(StorageError::JournalCorrupt)?,
            partial_fingerprint: partial_fingerprint.ok_or(StorageError::JournalCorrupt)?,
            verified_blocks: verified_blocks.ok_or(StorageError::JournalCorrupt)?,
            verified_transformed_bytes: verified_transformed_bytes
                .ok_or(StorageError::JournalCorrupt)?,
            resume_capability_hash: resume_capability_hash.ok_or(StorageError::JournalCorrupt)?,
            resume_secret_ref,
        })
    }
}

const JOURNAL_FILE_NAME: &str = "journal.cbor";

/// Writes `journal` to `dir/journal.cbor` using write-temp, flush, atomic-replace (coding
/// standard 14 §7). A crash at any point leaves either the previous valid journal (rename never
/// started/completed) or the new valid journal (rename completed) — never a partially written
/// or mixed file, because `std::fs::rename` on the same volume is a single filesystem operation.
///
/// # Errors
///
/// Returns [`StorageError::Io`] for filesystem failures and [`StorageError::JournalEncode`] if
/// `journal` cannot be serialized.
pub fn write_journal_atomic(dir: &Path, journal: &TransferJournalV1) -> Result<(), StorageError> {
    std::fs::create_dir_all(dir).map_err(|e| StorageError::io("create journal dir", dir, e))?;
    let final_path = dir.join(JOURNAL_FILE_NAME);
    let tmp_path = dir.join(format!("{JOURNAL_FILE_NAME}.tmp-{}", uuid::Uuid::new_v4()));

    let bytes = journal.to_cbor()?;
    write_temp_then_rename(&tmp_path, &final_path, &bytes)
}

fn write_temp_then_rename(
    tmp_path: &Path,
    final_path: &Path,
    bytes: &[u8],
) -> Result<(), StorageError> {
    {
        let mut file = std::fs::File::create(tmp_path)
            .map_err(|e| StorageError::io("create temp journal", tmp_path, e))?;
        file.write_all(bytes)
            .map_err(|e| StorageError::io("write temp journal", tmp_path, e))?;
        file.sync_all()
            .map_err(|e| StorageError::io("flush temp journal", tmp_path, e))?;
    }
    std::fs::rename(tmp_path, final_path)
        .map_err(|e| StorageError::io("replace journal", final_path, e))
}

/// Reads and validates the journal at `dir/journal.cbor`.
///
/// # Errors
///
/// Returns [`StorageError::Io`] if the file cannot be read, [`StorageError::JournalCorrupt`] for
/// malformed content, and [`StorageError::UnsupportedJournalVersion`] for a future format.
pub fn read_journal(dir: &Path) -> Result<TransferJournalV1, StorageError> {
    let final_path = dir.join(JOURNAL_FILE_NAME);
    let bytes =
        std::fs::read(&final_path).map_err(|e| StorageError::io("read journal", &final_path, e))?;
    TransferJournalV1::from_cbor(&bytes)
}

// ---------------------------------------------------------------------------------------------
// Stale partial discovery and bounded cleanup
// ---------------------------------------------------------------------------------------------

/// The partial-file naming convention from docs/05 §8.2, keyed by the stream directory name.
fn partial_file_path(stream_dir: &Path) -> PathBuf {
    let token = stream_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown");
    stream_dir.join(format!(".otx-part-{token}"))
}

/// A stale, application-owned transfer directory discovered under a transfers root.
#[derive(Debug, Clone)]
pub struct StaleTransferCandidate {
    pub dir: PathBuf,
    pub journal: TransferJournalV1,
    pub partial_file: PathBuf,
}

/// Scans `transfers_root` (an application-owned directory; never the user's destination
/// directory) for stream subdirectories whose journal has not been updated in at least
/// `stale_after_ms`. A subdirectory is only considered app-owned if it directly contains a
/// `journal.cbor`; anything else present in `transfers_root` is left alone.
///
/// # Errors
///
/// Returns [`StorageError::Io`] if `transfers_root` cannot be listed.
pub fn discover_stale_transfers(
    transfers_root: &Path,
    now_unix_ms: i64,
    stale_after_ms: i64,
) -> Result<Vec<StaleTransferCandidate>, StorageError> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(transfers_root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(StorageError::io("read transfers root", transfers_root, e)),
    };

    for entry in entries {
        let entry = entry.map_err(|e| StorageError::io("read dir entry", transfers_root, e))?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let journal_path = path.join(JOURNAL_FILE_NAME);
        if !journal_path.is_file() {
            continue;
        }
        let Ok(journal) = read_journal(&path) else {
            continue;
        };
        if now_unix_ms.saturating_sub(journal.updated_at_unix_ms) < stale_after_ms {
            continue;
        }
        let partial_file = partial_file_path(&path);
        out.push(StaleTransferCandidate {
            dir: path,
            journal,
            partial_file,
        });
    }

    Ok(out)
}

/// Deletes exactly the journal and partial file owned by `candidate`, then removes the now-empty
/// stream directory. Never a recursive directory delete: if unexpected extra files are present,
/// the final `remove_dir` fails silently (best-effort) and those files are left untouched.
///
/// # Errors
///
/// Returns [`StorageError::PathNotOwned`] if `candidate.dir` is not a direct child of
/// `transfers_root`, and [`StorageError::Io`] for other filesystem failures.
pub fn cleanup_stale_transfer(
    candidate: &StaleTransferCandidate,
    transfers_root: &Path,
) -> Result<(), StorageError> {
    let canonical_root = std::fs::canonicalize(transfers_root)
        .map_err(|e| StorageError::io("canonicalize transfers root", transfers_root, e))?;
    let canonical_dir = std::fs::canonicalize(&candidate.dir)
        .map_err(|e| StorageError::io("canonicalize candidate dir", &candidate.dir, e))?;
    if canonical_dir.parent() != Some(canonical_root.as_path()) {
        return Err(StorageError::PathNotOwned);
    }

    let journal_path = candidate.dir.join(JOURNAL_FILE_NAME);
    if journal_path.is_file() {
        std::fs::remove_file(&journal_path)
            .map_err(|e| StorageError::io("remove journal", &journal_path, e))?;
    }
    if candidate.partial_file.is_file() {
        std::fs::remove_file(&candidate.partial_file)
            .map_err(|e| StorageError::io("remove partial file", &candidate.partial_file, e))?;
    }
    let _ = std::fs::remove_dir(&candidate.dir);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Resume offer/accept reconciliation (pure logic; I/O and encryption happen in callers)
// ---------------------------------------------------------------------------------------------

/// Compresses a sorted, unique block-index list into contiguous `[start, count)` runs.
#[must_use]
pub fn ranges_from_verified_blocks(blocks: &[u32]) -> Vec<BlockRange> {
    let mut ranges = Vec::new();
    let mut iter = blocks.iter().copied();
    if let Some(first) = iter.next() {
        let mut start = first;
        let mut prev = first;
        let mut count = 1u32;
        for b in iter {
            if b == prev + 1 {
                count += 1;
                prev = b;
            } else {
                ranges.push(BlockRange { start, count });
                start = b;
                prev = b;
                count = 1;
            }
        }
        ranges.push(BlockRange { start, count });
    }
    ranges
}

/// Numeric error codes from docs/19 §21, used in [`ResumeDecision::error_code`].
const ERR_RESUME_AUTH: u32 = 0x0017;
const ERR_RESUME_STATE: u32 = 0x0018;

fn fingerprint_matches(
    local: &FileFingerprint,
    presented_length: u64,
    presented_hash: &[u8; 32],
) -> bool {
    local.size == presented_length
        && otx_crypto::constant_time_eq(&local.sample_hash, presented_hash)
}

/// Builds a `RESUME_OFFER` entry (sender side) from a local journal, a freshly measured source
/// fingerprint, and the capability retrieved from a [`ResumeSecretStore`] (docs/03 §16.2).
#[must_use]
pub fn build_offer_entry(
    journal: &TransferJournalV1,
    stream_uuid: [u8; 16],
    capability: &ResumeCapability,
    current_source_fingerprint: &FileFingerprint,
    operation: ResumeOperation,
) -> ResumeOfferEntry {
    ResumeOfferEntry {
        journal_uuid: *journal.journal_id.as_bytes(),
        stream_uuid,
        manifest_hash: journal.manifest_hash,
        resume_capability: *capability.as_bytes(),
        source_fingerprint_hash: current_source_fingerprint.sample_hash,
        current_source_length: current_source_fingerprint.size,
        completed_block_ranges: ranges_from_verified_blocks(&journal.verified_blocks),
        verified_transformed_bytes: journal.verified_transformed_bytes,
        operation,
    }
}

/// Reconciles a presented `RESUME_OFFER` entry against the receiver's local journal and produces
/// a `RESUME_ACCEPT` decision (docs/03 §16.2-16.3).
///
/// Checks, in order: constant-time capability hash match (else `Reject`/`ERR_RESUME_AUTH`), then
/// manifest hash and source/partial fingerprint agreement (else `RestartZero`/`ERR_RESUME_STATE`
/// — safe refusal without distinguishing which field mismatched, matching docs/03 §16.2's "without
/// exposing which secret field failed"). `current_partial_fingerprint` must be freshly measured
/// from the on-disk partial file by the caller immediately before this call.
#[must_use]
pub fn reconcile_offer_entry(
    journal: &TransferJournalV1,
    entry: &ResumeOfferEntry,
    presented_capability: &ResumeCapability,
    current_partial_fingerprint: &FileFingerprint,
) -> ResumeDecision {
    let stream_uuid = entry.stream_uuid;
    let presented_hash = otx_crypto::resume_capability_hash(presented_capability);

    if !otx_crypto::constant_time_eq(&presented_hash, &journal.resume_capability_hash) {
        return ResumeDecision {
            stream_uuid,
            decision: ResumeDecisionKind::Reject,
            reconciled_completed_ranges: Vec::new(),
            verified_transformed_bytes: 0,
            error_code: Some(ERR_RESUME_AUTH),
        };
    }

    let manifest_ok = entry.manifest_hash == journal.manifest_hash;
    let source_ok = fingerprint_matches(
        &journal.source_fingerprint,
        entry.current_source_length,
        &entry.source_fingerprint_hash,
    );
    let partial_ok = fingerprint_matches(
        &journal.partial_fingerprint,
        current_partial_fingerprint.size,
        &current_partial_fingerprint.sample_hash,
    );

    if !manifest_ok || !source_ok || !partial_ok {
        return ResumeDecision {
            stream_uuid,
            decision: ResumeDecisionKind::RestartZero,
            reconciled_completed_ranges: Vec::new(),
            verified_transformed_bytes: 0,
            error_code: Some(ERR_RESUME_STATE),
        };
    }

    ResumeDecision {
        stream_uuid,
        decision: ResumeDecisionKind::Accept,
        reconciled_completed_ranges: ranges_from_verified_blocks(&journal.verified_blocks),
        verified_transformed_bytes: journal.verified_transformed_bytes,
        error_code: None,
    }
}

// ---------------------------------------------------------------------------------------------
// ResumeSecretStore
// ---------------------------------------------------------------------------------------------

/// Opaque reference to a secret held by a [`ResumeSecretStore`]. Not itself sensitive and safe
/// to persist in a journal's `resume_secret_ref` field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretRef(pub String);

/// Platform-protected storage for restart-resume bearer credentials (docs/06 §11, docs/03 §16.1).
///
/// docs/06 §11 specifies this trait as `#[async_trait::async_trait]`. The rest of this workspace
/// (protocol/session/crypto/storage) is fully synchronous with no async runtime wired in yet, so
/// this trait is synchronous for now — DPAPI and local file I/O are blocking OS calls regardless.
/// An async adapter (for example, `tokio::task::spawn_blocking`) can wrap this trait without
/// changing its logic once Goal 8 introduces the Tauri async command boundary.
pub trait ResumeSecretStore: Send + Sync {
    /// Stores `capability` and returns a fresh opaque reference to it.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::SecretStoreUnavailable`] if no protected store exists on this
    /// platform, or [`StorageError::Io`]/[`StorageError::DpapiError`] on failure.
    fn put(&self, capability: &ResumeCapability) -> Result<SecretRef, StorageError>;

    /// Retrieves the capability previously stored under `reference`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::SecretNotFound`] if `reference` is unknown, and
    /// [`StorageError::SecretStoreUnavailable`] or [`StorageError::DpapiError`] on failure.
    fn get(&self, reference: &SecretRef) -> Result<ResumeCapability, StorageError>;

    /// Deletes the credential referenced by `reference`. Idempotent: deleting an unknown or
    /// already-deleted reference is not an error.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::SecretStoreUnavailable`] or [`StorageError::Io`] on failure.
    fn delete(&self, reference: &SecretRef) -> Result<(), StorageError>;
}

/// Fail-closed [`ResumeSecretStore`] for platforms without a certified protected-secret adapter.
///
/// docs/03 §16.1: "If the protected credential is unavailable, restart resume is refused and the
/// transfer restarts from zero." Only Windows DPAPI is certified today; every operation here
/// refuses rather than falling back to a weaker, uncertified protection scheme.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnavailableSecretStore;

impl ResumeSecretStore for UnavailableSecretStore {
    fn put(&self, _capability: &ResumeCapability) -> Result<SecretRef, StorageError> {
        Err(StorageError::SecretStoreUnavailable)
    }

    fn get(&self, _reference: &SecretRef) -> Result<ResumeCapability, StorageError> {
        Err(StorageError::SecretStoreUnavailable)
    }

    fn delete(&self, _reference: &SecretRef) -> Result<(), StorageError> {
        Err(StorageError::SecretStoreUnavailable)
    }
}

/// In-memory [`ResumeSecretStore`] for deterministic tests only. Never available in production
/// builds (gated behind the `test-util` Cargo feature).
#[cfg(feature = "test-util")]
#[derive(Default)]
pub struct InMemorySecretStore {
    inner: std::sync::Mutex<std::collections::HashMap<String, [u8; 32]>>,
}

#[cfg(feature = "test-util")]
impl ResumeSecretStore for InMemorySecretStore {
    fn put(&self, capability: &ResumeCapability) -> Result<SecretRef, StorageError> {
        let reference = SecretRef(uuid::Uuid::new_v4().to_string());
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(reference.0.clone(), *capability.as_bytes());
        Ok(reference)
    }

    fn get(&self, reference: &SecretRef) -> Result<ResumeCapability, StorageError> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&reference.0)
            .map(|bytes| ResumeCapability::from_bytes(*bytes))
            .ok_or(StorageError::SecretNotFound)
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), StorageError> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&reference.0);
        Ok(())
    }
}

#[cfg(windows)]
mod dpapi {
    use super::StorageError;
    use std::ptr::null_mut;

    #[allow(non_snake_case)]
    #[repr(C)]
    pub struct DATA_BLOB {
        pub cbData: u32,
        pub pbData: *mut u8,
    }

    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            pDataIn: *mut DATA_BLOB,
            szDataDescr: *const u16,
            pOptionalEntropy: *mut DATA_BLOB,
            pvReserved: *mut std::ffi::c_void,
            pPromptStruct: *mut std::ffi::c_void,
            dwFlags: u32,
            pDataOut: *mut DATA_BLOB,
        ) -> i32;

        fn CryptUnprotectData(
            pDataIn: *mut DATA_BLOB,
            ppszDataDescr: *mut *mut u16,
            pOptionalEntropy: *mut DATA_BLOB,
            pvReserved: *mut std::ffi::c_void,
            pPromptStruct: *mut std::ffi::c_void,
            dwFlags: u32,
            pDataOut: *mut DATA_BLOB,
        ) -> i32;

        fn LocalFree(hMem: isize) -> isize;
    }

    /// # Safety invariants (audited FFI module; coding standard 2.1)
    ///
    /// - `secret` outlives the `CryptProtectData` call; we only read from it.
    /// - `output_blob.pbData` is allocated by the OS and freed exactly once via `LocalFree`
    ///   before returning, on both the success and (implicitly, no allocation) failure paths.
    /// - The copy out of `output_blob.pbData` is bounded by `output_blob.cbData`, matching the
    ///   buffer the OS reported writing.
    pub fn encrypt(secret: &[u8]) -> Result<Vec<u8>, StorageError> {
        let mut input_blob = DATA_BLOB {
            cbData: u32::try_from(secret.len()).map_err(|_| StorageError::DpapiError)?,
            pbData: secret.as_ptr() as *mut u8,
        };
        let mut output_blob = DATA_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        let success = unsafe {
            CryptProtectData(
                &mut input_blob,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                0,
                &mut output_blob,
            )
        };
        if success == 0 {
            return Err(StorageError::DpapiError);
        }

        let mut result = vec![0u8; output_blob.cbData as usize];
        unsafe {
            std::ptr::copy_nonoverlapping(
                output_blob.pbData,
                result.as_mut_ptr(),
                output_blob.cbData as usize,
            );
            LocalFree(output_blob.pbData as isize);
        }
        Ok(result)
    }

    /// # Safety invariants
    ///
    /// Same as [`encrypt`]: bounded copy of an OS-allocated buffer, freed exactly once.
    pub fn decrypt(encrypted: &[u8]) -> Result<Vec<u8>, StorageError> {
        let mut input_blob = DATA_BLOB {
            cbData: u32::try_from(encrypted.len()).map_err(|_| StorageError::DpapiError)?,
            pbData: encrypted.as_ptr() as *mut u8,
        };
        let mut output_blob = DATA_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        let success = unsafe {
            CryptUnprotectData(
                &mut input_blob,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                0,
                &mut output_blob,
            )
        };
        if success == 0 {
            return Err(StorageError::DpapiError);
        }

        let mut result = vec![0u8; output_blob.cbData as usize];
        unsafe {
            std::ptr::copy_nonoverlapping(
                output_blob.pbData,
                result.as_mut_ptr(),
                output_blob.cbData as usize,
            );
            LocalFree(output_blob.pbData as isize);
        }
        Ok(result)
    }
}

/// Windows DPAPI-backed [`ResumeSecretStore`], scoped to the current user (docs/03 §16.1).
///
/// Each capability is stored as an individually DPAPI-encrypted file named by its opaque
/// [`SecretRef`] (a UUID) under `dir`. `dir` should be an application-private, non-roaming
/// per-user directory.
#[cfg(windows)]
pub struct WindowsDpapiSecretStore {
    dir: PathBuf,
}

#[cfg(windows)]
impl WindowsDpapiSecretStore {
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Resolves `reference` to a path, rejecting anything that is not the exact UUID form that
    /// [`ResumeSecretStore::put`] always generates (defense in depth against a corrupted or
    /// crafted journal `resume_secret_ref` field being used as a path component).
    fn secret_path(&self, reference: &SecretRef) -> Result<PathBuf, StorageError> {
        let id = uuid::Uuid::parse_str(&reference.0).map_err(|_| StorageError::SecretNotFound)?;
        Ok(self.dir.join(format!("{id}.secret")))
    }
}

#[cfg(windows)]
impl ResumeSecretStore for WindowsDpapiSecretStore {
    fn put(&self, capability: &ResumeCapability) -> Result<SecretRef, StorageError> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| StorageError::io("create secret store dir", &self.dir, e))?;
        let reference = SecretRef(uuid::Uuid::new_v4().to_string());
        let path = self.secret_path(&reference)?;
        let encrypted = dpapi::encrypt(capability.as_bytes())?;
        std::fs::write(&path, encrypted).map_err(|e| StorageError::io("write secret", &path, e))?;
        Ok(reference)
    }

    fn get(&self, reference: &SecretRef) -> Result<ResumeCapability, StorageError> {
        let path = self.secret_path(reference)?;
        let encrypted = std::fs::read(&path).map_err(|_| StorageError::SecretNotFound)?;
        let decrypted = dpapi::decrypt(&encrypted)?;
        let bytes: [u8; 32] = decrypted.try_into().map_err(|_| StorageError::DpapiError)?;
        Ok(ResumeCapability::from_bytes(bytes))
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), StorageError> {
        let path = self.secret_path(reference)?;
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(StorageError::io("delete secret", &path, e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("otx_storage_test_{label}_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    fn sample_fingerprint(seed: u8) -> FileFingerprint {
        FileFingerprint {
            size: 1000 + u64::from(seed),
            modified_unix_seconds: Some(1_700_000_000),
            sample_hash: [seed; 32],
        }
    }

    fn sample_journal() -> TransferJournalV1 {
        TransferJournalV1 {
            journal_id: uuid::Uuid::new_v4(),
            created_at_unix_ms: 1_700_000_000_000,
            updated_at_unix_ms: 1_700_000_100_000,
            manifest_hash: [0xAA; 32],
            source_fingerprint: sample_fingerprint(0x11),
            partial_fingerprint: sample_fingerprint(0x22),
            verified_blocks: vec![0, 1, 2, 3, 10, 11],
            verified_transformed_bytes: 65536,
            resume_capability_hash: [0xCC; 32],
            resume_secret_ref: Some("some-ref".to_string()),
        }
    }

    #[test]
    fn test_journal_cbor_roundtrip() -> Result<(), StorageError> {
        let journal = sample_journal();
        let bytes = journal.to_cbor()?;
        let decoded = TransferJournalV1::from_cbor(&bytes)?;
        assert_eq!(decoded, journal);
        Ok(())
    }

    #[test]
    fn test_journal_rejects_unsupported_version() -> Result<(), Box<dyn std::error::Error>> {
        use ciborium::value::Value;
        let map = Value::Map(vec![(Value::Integer(1.into()), Value::Integer(99.into()))]);
        let mut buf = Vec::new();
        ciborium::into_writer(&map, &mut buf)?;
        match TransferJournalV1::from_cbor(&buf) {
            Err(StorageError::UnsupportedJournalVersion(99)) => Ok(()),
            other => Err(format!("expected UnsupportedJournalVersion(99), got {other:?}").into()),
        }
    }

    #[test]
    fn test_write_read_journal_atomic_roundtrip() -> Result<(), StorageError> {
        let dir = temp_dir("atomic_roundtrip");
        let journal = sample_journal();
        write_journal_atomic(&dir, &journal)?;
        let read_back = read_journal(&dir)?;
        assert_eq!(read_back, journal);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn test_crash_before_rename_leaves_old_journal_valid() -> Result<(), StorageError> {
        let dir = temp_dir("crash_before_rename");
        let original = sample_journal();
        write_journal_atomic(&dir, &original)?;

        // Simulate a crash mid-checkpoint: write the new journal's bytes to a temp file but
        // never rename it over journal.cbor.
        let mut updated = original.clone();
        updated.verified_blocks.push(99);
        updated.updated_at_unix_ms += 1000;
        let tmp_path = dir.join(format!("{JOURNAL_FILE_NAME}.tmp-{}", uuid::Uuid::new_v4()));
        std::fs::write(&tmp_path, updated.to_cbor()?)
            .map_err(|e| StorageError::io("write", &tmp_path, e))?;

        // The live journal must still be the old, fully-valid one.
        let read_back = read_journal(&dir)?;
        assert_eq!(read_back, original);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn test_crash_after_rename_leaves_new_journal_valid() -> Result<(), StorageError> {
        let dir = temp_dir("crash_after_rename");
        let original = sample_journal();
        write_journal_atomic(&dir, &original)?;

        let mut updated = original;
        updated.verified_blocks.push(99);
        updated.updated_at_unix_ms += 1000;
        write_journal_atomic(&dir, &updated)?;

        let read_back = read_journal(&dir)?;
        assert_eq!(read_back, updated);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn test_fingerprint_detects_small_file_change() -> Result<(), StorageError> {
        let dir = temp_dir("fingerprint_small");
        let path = dir.join("file.bin");
        std::fs::write(&path, b"hello world").map_err(|e| StorageError::io("write", &path, e))?;
        let fp1 = compute_file_fingerprint(&path)?;

        std::fs::write(&path, b"hello world!").map_err(|e| StorageError::io("write", &path, e))?;
        let fp2 = compute_file_fingerprint(&path)?;

        assert_ne!(fp1.sample_hash, fp2.sample_hash);
        assert_ne!(fp1.size, fp2.size);

        std::fs::write(&path, b"hello world").map_err(|e| StorageError::io("write", &path, e))?;
        let fp3 = compute_file_fingerprint(&path)?;
        assert_eq!(fp1, fp3);

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn test_ranges_from_verified_blocks() {
        assert_eq!(ranges_from_verified_blocks(&[]), Vec::<BlockRange>::new());
        assert_eq!(
            ranges_from_verified_blocks(&[0, 1, 2, 3, 10, 11, 20]),
            vec![
                BlockRange { start: 0, count: 4 },
                BlockRange {
                    start: 10,
                    count: 2
                },
                BlockRange {
                    start: 20,
                    count: 1
                },
            ]
        );
    }

    #[test]
    fn test_stale_cleanup_removes_only_owned_files_leaves_unrelated() -> Result<(), StorageError> {
        let root = temp_dir("stale_cleanup_root");

        // A stale, owned transfer directory.
        let stale_dir = root.join("stream-a");
        let stale_journal = TransferJournalV1 {
            updated_at_unix_ms: 0,
            ..sample_journal()
        };
        write_journal_atomic(&stale_dir, &stale_journal)?;
        let stale_partial = partial_file_path(&stale_dir);
        std::fs::write(&stale_partial, b"partial bytes")
            .map_err(|e| StorageError::io("write", &stale_partial, e))?;

        // A fresh, owned transfer directory that must NOT be cleaned up.
        let fresh_dir = root.join("stream-b");
        let fresh_journal = TransferJournalV1 {
            updated_at_unix_ms: 2_000_000_000_000,
            ..sample_journal()
        };
        write_journal_atomic(&fresh_dir, &fresh_journal)?;

        // An unrelated file directly in the transfers root, not inside any owned directory.
        let unrelated_file = root.join("not_ours.txt");
        std::fs::write(&unrelated_file, b"do not touch")
            .map_err(|e| StorageError::io("write", &unrelated_file, e))?;

        // An unrelated, non-owned directory (no journal.cbor) that happens to be old-looking.
        let unrelated_dir = root.join("unrelated-dir");
        std::fs::create_dir_all(&unrelated_dir)
            .map_err(|e| StorageError::io("mkdir", &unrelated_dir, e))?;
        let unrelated_nested = unrelated_dir.join("keep_me.bin");
        std::fs::write(&unrelated_nested, b"keep")
            .map_err(|e| StorageError::io("write", &unrelated_nested, e))?;

        let candidates = discover_stale_transfers(&root, 2_000_000_000_000, 1_000_000_000_000)?;
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].dir, stale_dir);

        cleanup_stale_transfer(&candidates[0], &root)?;

        assert!(
            !stale_dir.exists(),
            "stale owned directory should be fully removed"
        );
        assert!(
            fresh_dir.join(JOURNAL_FILE_NAME).exists(),
            "fresh journal must survive"
        );
        assert!(unrelated_file.exists(), "unrelated root file must survive");
        assert!(
            unrelated_nested.exists(),
            "unrelated nested file must survive"
        );

        let _ = std::fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn test_cleanup_rejects_dir_outside_transfers_root() -> Result<(), StorageError> {
        let root = temp_dir("containment_root");
        let outside = temp_dir("containment_outside");
        let journal = sample_journal();
        write_journal_atomic(&outside, &journal)?;

        let candidate = StaleTransferCandidate {
            dir: outside.clone(),
            journal,
            partial_file: partial_file_path(&outside),
        };
        let result = cleanup_stale_transfer(&candidate, &root);
        assert!(matches!(result, Err(StorageError::PathNotOwned)));
        assert!(
            outside.join(JOURNAL_FILE_NAME).exists(),
            "directory outside root must survive"
        );

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
        Ok(())
    }

    fn build_matching_offer(
        journal: &TransferJournalV1,
        capability: &ResumeCapability,
    ) -> (ResumeOfferEntry, FileFingerprint) {
        let entry = build_offer_entry(
            journal,
            [0x22; 16],
            capability,
            &journal.source_fingerprint,
            ResumeOperation::ContinueSend,
        );
        (entry, journal.partial_fingerprint)
    }

    #[test]
    fn test_reconcile_accepts_matching_offer() {
        let capability = ResumeCapability::from_bytes([0x42; 32]);
        let mut journal = sample_journal();
        journal.resume_capability_hash = otx_crypto::resume_capability_hash(&capability);
        let (entry, partial_fp) = build_matching_offer(&journal, &capability);

        let decision = reconcile_offer_entry(&journal, &entry, &capability, &partial_fp);
        assert_eq!(decision.decision, ResumeDecisionKind::Accept);
        assert_eq!(
            decision.reconciled_completed_ranges,
            ranges_from_verified_blocks(&journal.verified_blocks)
        );
        assert_eq!(decision.error_code, None);
    }

    #[test]
    fn test_reconcile_rejects_wrong_capability() {
        let capability = ResumeCapability::from_bytes([0x42; 32]);
        let wrong_capability = ResumeCapability::from_bytes([0x99; 32]);
        let mut journal = sample_journal();
        journal.resume_capability_hash = otx_crypto::resume_capability_hash(&capability);
        let (entry, partial_fp) = build_matching_offer(&journal, &capability);

        let decision = reconcile_offer_entry(&journal, &entry, &wrong_capability, &partial_fp);
        assert_eq!(decision.decision, ResumeDecisionKind::Reject);
        assert_eq!(decision.error_code, Some(ERR_RESUME_AUTH));
        assert!(decision.reconciled_completed_ranges.is_empty());
    }

    #[test]
    fn test_reconcile_restarts_zero_on_modified_source() {
        let capability = ResumeCapability::from_bytes([0x42; 32]);
        let mut journal = sample_journal();
        journal.resume_capability_hash = otx_crypto::resume_capability_hash(&capability);
        let (mut entry, partial_fp) = build_matching_offer(&journal, &capability);
        // Source file changed since journal creation: sender now reports a different fingerprint.
        entry.source_fingerprint_hash = [0xFF; 32];

        let decision = reconcile_offer_entry(&journal, &entry, &capability, &partial_fp);
        assert_eq!(decision.decision, ResumeDecisionKind::RestartZero);
        assert_eq!(decision.error_code, Some(ERR_RESUME_STATE));
    }

    #[test]
    fn test_reconcile_restarts_zero_on_modified_partial_file() {
        let capability = ResumeCapability::from_bytes([0x42; 32]);
        let mut journal = sample_journal();
        journal.resume_capability_hash = otx_crypto::resume_capability_hash(&capability);
        let (entry, _) = build_matching_offer(&journal, &capability);
        // Partial file was modified/corrupted since the last checkpoint.
        let tampered_partial = FileFingerprint {
            sample_hash: [0xEE; 32],
            ..journal.partial_fingerprint
        };

        let decision = reconcile_offer_entry(&journal, &entry, &capability, &tampered_partial);
        assert_eq!(decision.decision, ResumeDecisionKind::RestartZero);
        assert_eq!(decision.error_code, Some(ERR_RESUME_STATE));
    }

    #[test]
    fn test_secret_store_unavailable_fails_closed() {
        let store = UnavailableSecretStore;
        let capability = ResumeCapability::from_bytes([0x01; 32]);
        assert!(matches!(
            store.put(&capability),
            Err(StorageError::SecretStoreUnavailable)
        ));
        let reference = SecretRef("anything".to_string());
        assert!(matches!(
            store.get(&reference),
            Err(StorageError::SecretStoreUnavailable)
        ));
        assert!(matches!(
            store.delete(&reference),
            Err(StorageError::SecretStoreUnavailable)
        ));
    }

    #[cfg(feature = "test-util")]
    #[test]
    fn test_in_memory_secret_store_roundtrip() {
        let store = InMemorySecretStore::default();
        let capability = ResumeCapability::from_bytes([0x55; 32]);
        let reference = store.put(&capability).expect("put succeeds");
        let fetched = store.get(&reference).expect("get succeeds");
        assert!(capability.ct_eq(&fetched));
        store.delete(&reference).expect("delete succeeds");
        assert!(matches!(
            store.get(&reference),
            Err(StorageError::SecretNotFound)
        ));
    }

    #[cfg(windows)]
    #[test]
    fn test_windows_dpapi_secret_store_roundtrip() -> Result<(), StorageError> {
        let dir = temp_dir("dpapi_store");
        let store = WindowsDpapiSecretStore::new(dir.clone());
        let capability = ResumeCapability::from_bytes([0x66; 32]);

        let reference = store.put(&capability)?;
        let fetched = store.get(&reference)?;
        assert!(capability.ct_eq(&fetched));

        store.delete(&reference)?;
        assert!(matches!(
            store.get(&reference),
            Err(StorageError::SecretNotFound)
        ));

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn test_windows_dpapi_secret_store_rejects_crafted_reference() {
        let dir = temp_dir("dpapi_store_reject");
        let store = WindowsDpapiSecretStore::new(dir.clone());
        let crafted = SecretRef("../../evil".to_string());
        assert!(matches!(
            store.get(&crafted),
            Err(StorageError::SecretNotFound)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

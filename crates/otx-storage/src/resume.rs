//! Stale-transfer discovery and restart-resume reconciliation
//! (`docs/03_PROTOCOL_SPECIFICATION.md` §16, `docs/08_IMPLEMENTATION_GOALS.md` Goal 7).

use std::path::{Path, PathBuf};

use otx_protocol::{BlockIndex, StreamUuid};
use uuid::Uuid;

use crate::error::StorageError;
use crate::fingerprint::FileFingerprint;
use crate::journal::{TransferJournalV1, read_journal, write_journal_atomic};
use crate::receive::{JOURNAL_PREFIX, journal_path_for, partial_path_for};
use crate::secret_store::{ResumeCapability, SecretRef};

/// A journal (and, for a receiving stream, its paired partial file) discovered on disk after a
/// restart, before any resume negotiation has happened.
///
/// Discovery only reads; it never deletes anything (`docs/08` Goal 7 exit gate: "stale cleanup
/// does not delete unrelated files"). Deciding whether to keep, resume, or discard a stale
/// transfer is the caller's policy.
#[derive(Debug, Clone)]
pub struct StaleTransfer {
    /// Stable identity of the discovered stream.
    pub stream_uuid: StreamUuid,
    /// Path of the discovered `.otx-part-<uuid>` partial file.
    pub partial_path: PathBuf,
    /// Path of the discovered `.otx-journal-<uuid>` journal file.
    pub journal_path: PathBuf,
    /// The journal's decoded, validated contents.
    pub journal: TransferJournalV1,
}

/// Scans `dir` (non-recursive) for `.otx-journal-*` files with a matching `.otx-part-*` partial
/// file, returning every entry that parses and validates.
///
/// A journal that fails to parse, fails its checksum, or has no matching partial file is skipped
/// rather than treated as fatal, so one corrupt entry cannot block discovery of the rest and
/// discovery never has to guess whether to delete it.
///
/// # Errors
///
/// Returns [`StorageError::Io`] only if `dir` exists but cannot be listed at all.
pub async fn discover_stale_transfers(dir: &Path) -> Result<Vec<StaleTransfer>, StorageError> {
    let mut results = Vec::new();

    let mut read_dir = match tokio::fs::read_dir(dir).await {
        Ok(read_dir) => read_dir,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(results),
        Err(source) => {
            return Err(StorageError::Io {
                operation: "read_dir",
                path: dir.to_path_buf(),
                source,
            });
        }
    };

    while let Some(entry) = read_dir
        .next_entry()
        .await
        .map_err(|source| StorageError::Io {
            operation: "read_dir entry",
            path: dir.to_path_buf(),
            source,
        })?
    {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Some(uuid_text) = name.strip_prefix(JOURNAL_PREFIX) else {
            continue;
        };
        let Ok(uuid) = Uuid::parse_str(uuid_text) else {
            continue;
        };
        let stream_uuid = StreamUuid(uuid);
        let journal_path = entry.path();
        let partial_path = partial_path_for(dir, stream_uuid);

        let Ok(journal) = read_journal(&journal_path).await else {
            continue;
        };
        if !tokio::fs::try_exists(&partial_path).await.unwrap_or(false) {
            continue;
        }
        results.push(StaleTransfer {
            stream_uuid,
            partial_path,
            journal_path,
            journal,
        });
    }

    Ok(results)
}

/// A `RESUME_OFFER` entry after the fresh session has decrypted and authenticated it.
///
/// (`docs/03` §16.2, `docs/19_PAYLOAD_SCHEMAS.md` §19). Session/transport handling that produces
/// this value is out of Goal 7 scope; this module only reconciles it against local journal state.
pub struct PresentedResumeClaim {
    /// Stream the claim is presented for.
    pub stream_uuid: StreamUuid,
    /// Manifest hash the presenting endpoint claims this stream was accepted under.
    pub manifest_hash: [u8; 32],
    /// The freshly presented, already-authenticated resume capability.
    pub presented_capability: ResumeCapability,
    /// The presenting endpoint's current source-file fingerprint.
    pub source_fingerprint: FileFingerprint,
}

/// Outcome of reconciling a [`PresentedResumeClaim`] against local journal and partial-file state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconcileDecision {
    /// Resume is authorized; data may resume from these already-verified blocks.
    Resume {
        /// Block indices already verified before the restart.
        verified_blocks: Vec<BlockIndex>,
        /// Sum of the logical lengths of `verified_blocks`.
        verified_transformed_bytes: u64,
    },
    /// Resume is refused; the stream must restart from zero. Never reveals which specific check
    /// failed to the wire (`docs/03` §16.2: "without exposing which secret field failed") — only
    /// to local logs/tests via `reason`.
    RestartFromZero {
        /// Why resume was refused (local diagnostics only, never sent on the wire).
        reason: &'static str,
    },
}

/// Reconciles a presented resume claim against the local journal for `claim.stream_uuid` under
/// `dir`, updating and persisting the journal's `source_fingerprint` on a successful resume.
///
/// Checks, in order: a local journal exists; the presented capability hashes to the stored
/// `resume_capability_hash` (compared in constant time, `docs/14` §6); the manifest hash matches;
/// the receiver's own partial file still matches the journal's `partial_fingerprint` (docs/08 Goal
/// 7: "handle destination partial-file modification"); and, if a source fingerprint was already
/// recorded from an earlier resume, that it still matches (docs/08 Goal 7: "handle source-file
/// modification since journal creation"). Any failure returns [`ReconcileDecision::RestartFromZero`]
/// rather than an error — a mismatch is an expected, safely-handled outcome, not a fault.
///
/// # Errors
///
/// Returns [`StorageError::Io`] only if reading the partial file's fingerprint fails for a reason
/// other than the file being absent, or if persisting the updated journal fails.
pub async fn reconcile_offer_entry(
    dir: &Path,
    claim: &PresentedResumeClaim,
    now_unix_ms: i64,
) -> Result<ReconcileDecision, StorageError> {
    let journal_path = journal_path_for(dir, claim.stream_uuid);
    let Ok(mut journal) = read_journal(&journal_path).await else {
        return Ok(ReconcileDecision::RestartFromZero {
            reason: "no local journal for this stream",
        });
    };

    let presented_hash = claim.presented_capability.sha256_hash();
    if !ct_eq(&presented_hash, &journal.resume_capability_hash) {
        return Ok(ReconcileDecision::RestartFromZero {
            reason: "resume capability hash mismatch",
        });
    }
    if journal.manifest_hash != claim.manifest_hash {
        return Ok(ReconcileDecision::RestartFromZero {
            reason: "manifest hash mismatch",
        });
    }

    let partial_path = partial_path_for(dir, claim.stream_uuid);
    let current_partial_fingerprint = match FileFingerprint::compute(&partial_path).await {
        Ok(fingerprint) => fingerprint,
        Err(StorageError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ReconcileDecision::RestartFromZero {
                reason: "partial file is missing",
            });
        }
        Err(err) => return Err(err),
    };
    if !current_partial_fingerprint.is_unchanged_from(&journal.partial_fingerprint) {
        return Ok(ReconcileDecision::RestartFromZero {
            reason: "partial file changed since the journal was written",
        });
    }

    let has_prior_source_fingerprint = journal.source_fingerprint != FileFingerprint::unknown();
    if has_prior_source_fingerprint
        && !claim
            .source_fingerprint
            .is_unchanged_from(&journal.source_fingerprint)
    {
        return Ok(ReconcileDecision::RestartFromZero {
            reason: "source file changed since the last reconcile",
        });
    }

    journal.source_fingerprint = claim.source_fingerprint.clone();
    journal.updated_at_unix_ms = now_unix_ms;
    write_journal_atomic(&journal_path, &journal).await?;

    Ok(ReconcileDecision::Resume {
        verified_blocks: journal.verified_blocks,
        verified_transformed_bytes: journal.verified_transformed_bytes,
    })
}

/// The sender-side entry a fresh `RESUME_OFFER` would carry for one stream (`docs/19` §19), built
/// from a local sender journal and its protected capability.
pub struct OfferEntry {
    /// Identity of the sender's local journal for this stream.
    pub journal_id: Uuid,
    /// Stream this offer entry is for.
    pub stream_uuid: StreamUuid,
    /// Manifest hash the sender accepted this stream under.
    pub manifest_hash: [u8; 32],
    /// The sender's recovered resume capability, ready to present fresh.
    pub presented_capability: ResumeCapability,
    /// The sender's current source-file fingerprint.
    pub source_fingerprint: FileFingerprint,
    /// `(start, count)` pairs, sorted and non-overlapping, matching the wire's run-length
    /// encoding of completed block ranges (`docs/19` §19 key 7).
    pub completed_block_ranges: Vec<(u32, u32)>,
    /// Sum of the logical lengths of the sender's verified blocks.
    pub verified_transformed_bytes: u64,
}

/// Builds the `RESUME_OFFER` entry for `stream_uuid` from the sender's local journal under
/// `journal_dir`, recovering its protected capability from `secret_store`.
///
/// # Errors
///
/// Returns [`StorageError::Io`]/journal errors if the journal cannot be read, or
/// [`StorageError::SecretNotFound`]/[`StorageError::SecretStore`] if the capability cannot be
/// recovered.
pub async fn build_offer_entry(
    journal_dir: &Path,
    stream_uuid: StreamUuid,
    secret_store: &dyn crate::secret_store::ResumeSecretStore,
) -> Result<OfferEntry, StorageError> {
    let journal_path = journal_path_for(journal_dir, stream_uuid);
    let journal = read_journal(&journal_path).await?;
    let secret_ref = journal
        .resume_secret_ref
        .as_ref()
        .ok_or(StorageError::SecretNotFound)?;
    let presented_capability = secret_store.get(&SecretRef(secret_ref.clone())).await?;

    Ok(OfferEntry {
        journal_id: journal.journal_id,
        stream_uuid: journal.stream_uuid,
        manifest_hash: journal.manifest_hash,
        presented_capability,
        source_fingerprint: journal.source_fingerprint,
        completed_block_ranges: compress_into_ranges(&journal.verified_blocks),
        verified_transformed_bytes: journal.verified_transformed_bytes,
    })
}

/// Run-length encodes sorted, deduplicated block indices into `(start, count)` ranges.
fn compress_into_ranges(indices: &[BlockIndex]) -> Vec<(u32, u32)> {
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for index in indices {
        if let Some(last) = ranges.last_mut()
            && last.0 + last.1 == index.0
        {
            last.1 += 1;
            continue;
        }
        ranges.push((index.0, 1));
    }
    ranges
}

/// Constant-time byte-slice equality for a secret-derived hash comparison (`docs/14` §6).
fn ct_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    reason = "panicking on an unexpected index is the correct test-failure behavior"
)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use otx_protocol::{BlockIndex, StreamUuid};
    use uuid::Uuid;

    use super::{
        PresentedResumeClaim, ReconcileDecision, build_offer_entry, compress_into_ranges,
        discover_stale_transfers, reconcile_offer_entry,
    };
    use crate::error::StorageError;
    use crate::fingerprint::FileFingerprint;
    use crate::journal::{TransferJournalV1, write_journal_atomic};
    use crate::receive::{journal_path_for, partial_path_for};
    use crate::secret_store::{ResumeCapability, ResumeSecretStore, SecretRef};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[derive(Default)]
    struct MemorySecretStore(Mutex<HashMap<String, [u8; 32]>>);

    #[async_trait::async_trait]
    impl ResumeSecretStore for MemorySecretStore {
        async fn put(&self, capability: &ResumeCapability) -> Result<SecretRef, StorageError> {
            let reference = SecretRef(Uuid::new_v4().to_string());
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(reference.0.clone(), *capability.as_bytes());
            Ok(reference)
        }

        async fn get(&self, reference: &SecretRef) -> Result<ResumeCapability, StorageError> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&reference.0)
                .map(|bytes| ResumeCapability::from_bytes(*bytes))
                .ok_or(StorageError::SecretNotFound)
        }

        async fn delete(&self, reference: &SecretRef) -> Result<(), StorageError> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&reference.0);
            Ok(())
        }
    }

    fn sample_fingerprint(size: u64) -> FileFingerprint {
        FileFingerprint {
            size,
            modified_unix_seconds: Some(1),
            sample_hash: [5u8; 32],
        }
    }

    async fn write_receiving_journal(
        dir: &std::path::Path,
        stream_uuid: StreamUuid,
        capability: &ResumeCapability,
    ) -> Result<(), Box<dyn std::error::Error>> {
        tokio::fs::write(partial_path_for(dir, stream_uuid), b"partial-bytes").await?;
        let partial_fingerprint =
            FileFingerprint::compute(&partial_path_for(dir, stream_uuid)).await?;
        let mut journal = TransferJournalV1::new_receiving(
            1_000,
            stream_uuid,
            [9u8; 32],
            "example.bin".to_owned(),
            100,
            100,
            10,
            10,
            10,
            FileFingerprint::unknown(),
            partial_fingerprint,
            capability.sha256_hash(),
        );
        journal.record_verified_block(1_000, BlockIndex(0))?;
        journal.record_verified_block(1_000, BlockIndex(1))?;
        write_journal_atomic(&journal_path_for(dir, stream_uuid), &journal).await?;
        Ok(())
    }

    #[tokio::test]
    async fn discover_finds_valid_pairs_and_skips_the_rest() -> TestResult {
        let dir = tempfile::tempdir()?;
        let capability = ResumeCapability::from_bytes([7u8; 32]);
        let stream_uuid = StreamUuid::new_random();
        write_receiving_journal(dir.path(), stream_uuid, &capability).await?;

        // A journal with no matching partial file must be skipped.
        let orphan = StreamUuid::new_random();
        let orphan_journal = TransferJournalV1::new_receiving(
            1_000,
            orphan,
            [1u8; 32],
            "orphan.bin".to_owned(),
            1,
            1,
            1,
            1,
            1,
            FileFingerprint::unknown(),
            FileFingerprint::unknown(),
            [0u8; 32],
        );
        write_journal_atomic(&journal_path_for(dir.path(), orphan), &orphan_journal).await?;

        // An unrelated file must be ignored entirely.
        tokio::fs::write(dir.path().join("notes.txt"), b"hello").await?;

        let found = discover_stale_transfers(dir.path()).await?;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].stream_uuid, stream_uuid);
        assert_eq!(
            found[0].journal.verified_blocks,
            vec![BlockIndex(0), BlockIndex(1)]
        );
        Ok(())
    }

    #[tokio::test]
    async fn discover_on_missing_directory_returns_empty() -> TestResult {
        let found = discover_stale_transfers(std::path::Path::new("no-such-directory-xyz")).await?;
        assert!(found.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn reconcile_accepts_matching_claim_and_records_source_fingerprint() -> TestResult {
        let dir = tempfile::tempdir()?;
        let capability = ResumeCapability::from_bytes([7u8; 32]);
        let stream_uuid = StreamUuid::new_random();
        write_receiving_journal(dir.path(), stream_uuid, &capability).await?;

        let claim = PresentedResumeClaim {
            stream_uuid,
            manifest_hash: [9u8; 32],
            presented_capability: ResumeCapability::from_bytes([7u8; 32]),
            source_fingerprint: sample_fingerprint(100),
        };
        let decision = reconcile_offer_entry(dir.path(), &claim, 2_000).await?;
        assert_eq!(
            decision,
            ReconcileDecision::Resume {
                verified_blocks: vec![BlockIndex(0), BlockIndex(1)],
                verified_transformed_bytes: 20,
            }
        );

        // A second reconcile with a different source fingerprint must now be refused.
        let second_claim = PresentedResumeClaim {
            source_fingerprint: sample_fingerprint(999),
            ..claim
        };
        let second_decision = reconcile_offer_entry(dir.path(), &second_claim, 3_000).await?;
        assert!(matches!(
            second_decision,
            ReconcileDecision::RestartFromZero { .. }
        ));
        Ok(())
    }

    #[tokio::test]
    async fn reconcile_rejects_wrong_capability() -> TestResult {
        let dir = tempfile::tempdir()?;
        let capability = ResumeCapability::from_bytes([7u8; 32]);
        let stream_uuid = StreamUuid::new_random();
        write_receiving_journal(dir.path(), stream_uuid, &capability).await?;

        let claim = PresentedResumeClaim {
            stream_uuid,
            manifest_hash: [9u8; 32],
            presented_capability: ResumeCapability::from_bytes([200u8; 32]),
            source_fingerprint: sample_fingerprint(100),
        };
        let decision = reconcile_offer_entry(dir.path(), &claim, 2_000).await?;
        assert!(matches!(
            decision,
            ReconcileDecision::RestartFromZero { .. }
        ));
        Ok(())
    }

    #[tokio::test]
    async fn reconcile_rejects_modified_partial_file() -> TestResult {
        let dir = tempfile::tempdir()?;
        let capability = ResumeCapability::from_bytes([7u8; 32]);
        let stream_uuid = StreamUuid::new_random();
        write_receiving_journal(dir.path(), stream_uuid, &capability).await?;
        tokio::fs::write(partial_path_for(dir.path(), stream_uuid), b"tampered!!!").await?;

        let claim = PresentedResumeClaim {
            stream_uuid,
            manifest_hash: [9u8; 32],
            presented_capability: capability,
            source_fingerprint: sample_fingerprint(100),
        };
        let decision = reconcile_offer_entry(dir.path(), &claim, 2_000).await?;
        assert!(matches!(
            decision,
            ReconcileDecision::RestartFromZero { .. }
        ));
        Ok(())
    }

    #[tokio::test]
    async fn reconcile_with_no_journal_restarts_from_zero() -> TestResult {
        let dir = tempfile::tempdir()?;
        let claim = PresentedResumeClaim {
            stream_uuid: StreamUuid::new_random(),
            manifest_hash: [0u8; 32],
            presented_capability: ResumeCapability::from_bytes([0u8; 32]),
            source_fingerprint: sample_fingerprint(1),
        };
        let decision = reconcile_offer_entry(dir.path(), &claim, 1_000).await?;
        assert!(matches!(
            decision,
            ReconcileDecision::RestartFromZero { .. }
        ));
        Ok(())
    }

    #[tokio::test]
    async fn build_offer_entry_round_trips_through_a_secret_store() -> TestResult {
        let dir = tempfile::tempdir()?;
        let secret_store = MemorySecretStore::default();
        let stream_uuid = StreamUuid::new_random();
        let capability = ResumeCapability::from_bytes([4u8; 32]);
        let reference = secret_store.put(&capability).await?;

        let mut journal = TransferJournalV1::new_sending(
            1_000,
            stream_uuid,
            [3u8; 32],
            "sender-local.bin".to_owned(),
            50,
            50,
            10,
            5,
            10,
            FileFingerprint::unknown(),
            capability.sha256_hash(),
            reference.0,
        );
        journal.record_verified_block(1_000, BlockIndex(0))?;
        journal.record_verified_block(1_000, BlockIndex(1))?;
        journal.record_verified_block(1_000, BlockIndex(2))?;
        write_journal_atomic(&journal_path_for(dir.path(), stream_uuid), &journal).await?;

        let entry = build_offer_entry(dir.path(), stream_uuid, &secret_store).await?;
        assert_eq!(entry.stream_uuid, stream_uuid);
        assert_eq!(entry.completed_block_ranges, vec![(0, 3)]);
        assert_eq!(entry.presented_capability.as_bytes(), capability.as_bytes());
        Ok(())
    }

    #[test]
    fn compress_into_ranges_merges_consecutive_indices() {
        let indices = [0, 1, 2, 5, 6, 8].map(BlockIndex);
        assert_eq!(compress_into_ranges(&indices), vec![(0, 3), (5, 2), (8, 1)]);
        assert_eq!(compress_into_ranges(&[]), Vec::<(u32, u32)>::new());
    }
}

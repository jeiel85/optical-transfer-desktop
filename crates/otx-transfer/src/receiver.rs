//! Incoming-stream reception: incremental block writes and journal checkpointing
//! (`docs/02_SYSTEM_ARCHITECTURE.md` §2.4, `docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §4).
//!
//! `FileReceiver` never buffers a whole file in memory (`docs/14_CODING_STANDARDS.md` §11): each
//! verified block is written straight through [`ReceiveStorage::write_block`] to the receiver's
//! `.otx-part-<stream-uuid>` partial file, and progress is checkpointed to a
//! [`TransferJournalV1`] so a killed process can resume at the last verified block boundary
//! (`docs/08_IMPLEMENTATION_GOALS.md` Goal 7).

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use otx_protocol::{BlockIndex, StreamUuid};
use otx_storage::{
    AcceptedFile, CollisionPolicy, CommittedFile, FileFingerprint, PartialFile, ReceiveStorage,
    StorageError, TransferJournalV1, VerifiedFile, journal_path_for, partial_path_for,
    read_journal,
};

/// One decoded, already-verified event delivered to a [`FileReceiver`].
///
/// Decryption, replay-window checks, and FEC symbol reconstruction happen upstream (session/FEC
/// actors); by the time an [`IncomingBlockEvent::Block`] reaches `FileReceiver`, `bytes` is the
/// verified plaintext of one whole transformed block, not a raw wire `DATA`/`REPAIR` symbol.
pub enum IncomingBlockEvent {
    /// One fully reconstructed, verified block.
    Block {
        /// Zero-based index of this block within the transformed stream.
        index: BlockIndex,
        /// Verified plaintext bytes of this block.
        bytes: Vec<u8>,
    },
    /// The sender's `FIN` (`docs/03_PROTOCOL_SPECIFICATION.md` §14.1).
    Fin(FinSummary),
}

/// Digest/length fields carried by `FIN`.
pub struct FinSummary {
    /// SHA-256 of the original (pre-transform) file, as claimed by the sender.
    pub original_sha256: [u8; 32],
    /// SHA-256 of the transformed stream, as claimed by the sender.
    pub transformed_sha256: [u8; 32],
    /// Original (pre-transform) file length in bytes, as claimed by the sender.
    pub original_len: u64,
    /// Transformed (on-wire) stream length in bytes, as claimed by the sender.
    pub transformed_len: u64,
}

/// Result of handling one [`IncomingBlockEvent`].
#[derive(Debug)]
pub enum ReceiveOutcome {
    /// A new block was written and checkpointed (or is pending the next checkpoint batch).
    BlockAccepted {
        /// Total verified transformed bytes after accepting this block.
        verified_transformed_bytes: u64,
    },
    /// A duplicate of an already-verified block was ignored (`docs/06` §13 idempotency rules).
    BlockAlreadyVerified,
    /// `FIN` verified and the file was committed to its final destination.
    Committed(CommittedFile),
}

/// Errors from [`FileReceiver::handle_incoming_frame`] and construction.
#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    /// A storage-layer operation failed.
    #[error(transparent)]
    Storage(#[from] StorageError),
    /// A block's byte length did not match the manifest's declared length for that index.
    #[error("received block {index:?} has length {actual}, expected {expected}")]
    BlockLengthMismatch {
        /// The block index that failed the check.
        index: BlockIndex,
        /// The length actually received.
        actual: usize,
        /// The length the manifest declares for this index.
        expected: u64,
    },
    /// A block arrived after the receiver had already completed or failed.
    #[error("a block was received while the receiver is not in the Receiving state")]
    WrongState,
    /// `FIN` arrived while blocks were still unverified.
    #[error("FIN was received before all blocks were verified")]
    IncompleteAtFin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReceiverState {
    Receiving,
    Completed,
}

/// Receives one incoming file stream, writing verified blocks straight to disk and checkpointing
/// resume state as it goes.
pub struct FileReceiver<S: ReceiveStorage> {
    storage: S,
    partial: PartialFile,
    journal: TransferJournalV1,
    collision_policy: CollisionPolicy,
    state: ReceiverState,
    checkpoint_every: u32,
    blocks_since_checkpoint: u32,
}

impl<S: ReceiveStorage> FileReceiver<S> {
    /// Starts receiving a freshly accepted (never-before-seen) stream.
    ///
    /// `checkpoint_every` selects the block-count batching interval for journal checkpoints; `1`
    /// checkpoints after every block. A value of `0` is treated as `1`.
    ///
    /// # Errors
    ///
    /// Propagates [`ReceiveStorage::prepare`] and [`otx_storage::read_journal`] errors.
    pub async fn offer(
        storage: S,
        offer: AcceptedFile,
        collision_policy: CollisionPolicy,
        checkpoint_every: u32,
    ) -> Result<Self, TransferError> {
        let partial = storage.prepare(&offer).await?;
        let journal = read_journal(&partial.journal_path).await?;
        Ok(Self {
            storage,
            partial,
            journal,
            collision_policy,
            state: ReceiverState::Receiving,
            checkpoint_every: checkpoint_every.max(1),
            blocks_since_checkpoint: 0,
        })
    }

    /// Re-hydrates a `FileReceiver` for a stream that
    /// [`otx_storage::reconcile_offer_entry`] has already authorized to resume, from the journal
    /// that call persisted.
    ///
    /// # Errors
    ///
    /// Propagates [`otx_storage::read_journal`] errors.
    pub async fn resume(
        storage: S,
        destination_dir: &Path,
        stream_uuid: StreamUuid,
        collision_policy: CollisionPolicy,
        checkpoint_every: u32,
    ) -> Result<Self, TransferError> {
        let journal_path = journal_path_for(destination_dir, stream_uuid);
        let journal = read_journal(&journal_path).await?;
        let partial = PartialFile {
            stream_uuid,
            partial_path: partial_path_for(destination_dir, stream_uuid),
            journal_path,
            block_size: journal.block_size,
        };
        Ok(Self {
            storage,
            partial,
            journal,
            collision_policy,
            state: ReceiverState::Receiving,
            checkpoint_every: checkpoint_every.max(1),
            blocks_since_checkpoint: 0,
        })
    }

    /// Number of verified transformed bytes so far (`docs/02` §2.4: "progress based on verified
    /// bytes").
    #[must_use]
    pub const fn verified_transformed_bytes(&self) -> u64 {
        self.journal.verified_transformed_bytes
    }

    /// Handles one incoming block or the terminal `FIN`.
    ///
    /// # Errors
    ///
    /// Returns [`TransferError::WrongState`] if called after completion,
    /// [`TransferError::BlockLengthMismatch`] if a block's length does not match the manifest,
    /// [`TransferError::IncompleteAtFin`] if `FIN` arrives before every block is verified, or a
    /// wrapped [`StorageError`] from the underlying [`ReceiveStorage`].
    pub async fn handle_incoming_frame(
        &mut self,
        event: IncomingBlockEvent,
    ) -> Result<ReceiveOutcome, TransferError> {
        if self.state != ReceiverState::Receiving {
            return Err(TransferError::WrongState);
        }
        match event {
            IncomingBlockEvent::Block { index, bytes } => self.handle_block(index, bytes).await,
            IncomingBlockEvent::Fin(summary) => self.handle_fin(summary).await,
        }
    }

    async fn handle_block(
        &mut self,
        index: BlockIndex,
        bytes: Vec<u8>,
    ) -> Result<ReceiveOutcome, TransferError> {
        // Duplicate data symbol/block is ignored, not reprocessed (`docs/06` §13).
        if self.journal.verified_blocks.binary_search(&index).is_ok() {
            return Ok(ReceiveOutcome::BlockAlreadyVerified);
        }
        if index.0 >= self.journal.block_count {
            return Err(StorageError::BlockOutOfBounds {
                index,
                block_count: self.journal.block_count,
            }
            .into());
        }
        let expected = self.journal.expected_block_len(index);
        let actual = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if actual != expected {
            return Err(TransferError::BlockLengthMismatch {
                index,
                actual: bytes.len(),
                expected,
            });
        }

        self.storage
            .write_block(&self.partial, index, &bytes)
            .await?;
        self.journal.record_verified_block(now_unix_ms(), index)?;

        self.blocks_since_checkpoint = self.blocks_since_checkpoint.saturating_add(1);
        if self.blocks_since_checkpoint >= self.checkpoint_every {
            self.checkpoint().await?;
        }

        Ok(ReceiveOutcome::BlockAccepted {
            verified_transformed_bytes: self.journal.verified_transformed_bytes,
        })
    }

    async fn handle_fin(&mut self, summary: FinSummary) -> Result<ReceiveOutcome, TransferError> {
        if !self.journal.is_complete() {
            return Err(TransferError::IncompleteAtFin);
        }
        // Durably checkpoint every verified block before attempting commit.
        self.checkpoint().await?;

        let verification = VerifiedFile {
            original_sha256: summary.original_sha256,
            transformed_sha256: summary.transformed_sha256,
            original_len: summary.original_len,
            transformed_len: summary.transformed_len,
            final_display_name: self.journal.sanitized_name.clone(),
            collision_policy: self.collision_policy,
        };
        let committed = self
            .storage
            .commit(self.partial.clone(), verification)
            .await?;
        self.state = ReceiverState::Completed;
        Ok(ReceiveOutcome::Committed(committed))
    }

    async fn checkpoint(&mut self) -> Result<(), TransferError> {
        self.journal.partial_fingerprint =
            FileFingerprint::compute(&self.partial.partial_path).await?;
        self.storage
            .checkpoint(&self.partial, &self.journal)
            .await?;
        self.blocks_since_checkpoint = 0;
        Ok(())
    }
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::{FileReceiver, FinSummary, IncomingBlockEvent, ReceiveOutcome, TransferError};
    use otx_protocol::{BlockIndex, StreamUuid};
    use otx_storage::{AcceptedFile, CollisionPolicy, FilesystemReceiveStorage};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn offer(destination_dir: std::path::PathBuf) -> AcceptedFile {
        AcceptedFile {
            destination_dir,
            stream_uuid: StreamUuid::new_random(),
            sanitized_name: "hello.txt".to_owned(),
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

    async fn feed_all_blocks_and_fin(
        receiver: &mut FileReceiver<FilesystemReceiveStorage>,
        blocks: &[&[u8]],
    ) -> Result<ReceiveOutcome, TransferError> {
        for (i, block) in blocks.iter().enumerate() {
            let index = BlockIndex(u32::try_from(i).unwrap_or(u32::MAX));
            receiver
                .handle_incoming_frame(IncomingBlockEvent::Block {
                    index,
                    bytes: block.to_vec(),
                })
                .await?;
        }
        let full: Vec<u8> = blocks.concat();
        let digest: [u8; 32] = Sha256::digest(&full).into();
        receiver
            .handle_incoming_frame(IncomingBlockEvent::Fin(FinSummary {
                original_sha256: digest,
                transformed_sha256: digest,
                original_len: full.len() as u64,
                transformed_len: full.len() as u64,
            }))
            .await
    }

    #[tokio::test]
    async fn receives_and_commits_a_small_file() -> TestResult {
        let dir = tempfile::tempdir()?;
        let mut receiver = FileReceiver::offer(
            FilesystemReceiveStorage::new(),
            offer(dir.path().to_path_buf()),
            CollisionPolicy::Reject,
            1,
        )
        .await?;

        let blocks: [&[u8]; 3] = [b"abcd", b"efgh", b"ij"];
        let outcome = feed_all_blocks_and_fin(&mut receiver, &blocks).await?;

        let ReceiveOutcome::Committed(committed) = outcome else {
            return Err(format!("expected Committed, got {outcome:?}").into());
        };
        let on_disk = tokio::fs::read(&committed.final_path).await?;
        assert_eq!(on_disk, blocks.concat());
        Ok(())
    }

    #[tokio::test]
    async fn duplicate_block_is_ignored_not_rewritten() -> TestResult {
        let dir = tempfile::tempdir()?;
        let mut receiver = FileReceiver::offer(
            FilesystemReceiveStorage::new(),
            offer(dir.path().to_path_buf()),
            CollisionPolicy::Reject,
            1,
        )
        .await?;

        receiver
            .handle_incoming_frame(IncomingBlockEvent::Block {
                index: BlockIndex(0),
                bytes: b"abcd".to_vec(),
            })
            .await?;
        let outcome = receiver
            .handle_incoming_frame(IncomingBlockEvent::Block {
                index: BlockIndex(0),
                bytes: b"abcd".to_vec(),
            })
            .await?;

        assert!(matches!(outcome, ReceiveOutcome::BlockAlreadyVerified));
        assert_eq!(receiver.verified_transformed_bytes(), 4);
        Ok(())
    }

    #[tokio::test]
    async fn wrong_length_block_is_rejected() -> TestResult {
        let dir = tempfile::tempdir()?;
        let mut receiver = FileReceiver::offer(
            FilesystemReceiveStorage::new(),
            offer(dir.path().to_path_buf()),
            CollisionPolicy::Reject,
            1,
        )
        .await?;

        let result = receiver
            .handle_incoming_frame(IncomingBlockEvent::Block {
                index: BlockIndex(0),
                bytes: b"toolong-bytes".to_vec(),
            })
            .await;
        assert!(matches!(
            result,
            Err(TransferError::BlockLengthMismatch { .. })
        ));
        Ok(())
    }

    #[tokio::test]
    async fn fin_before_all_blocks_verified_is_rejected() -> TestResult {
        let dir = tempfile::tempdir()?;
        let mut receiver = FileReceiver::offer(
            FilesystemReceiveStorage::new(),
            offer(dir.path().to_path_buf()),
            CollisionPolicy::Reject,
            1,
        )
        .await?;
        receiver
            .handle_incoming_frame(IncomingBlockEvent::Block {
                index: BlockIndex(0),
                bytes: b"abcd".to_vec(),
            })
            .await?;

        let result = receiver
            .handle_incoming_frame(IncomingBlockEvent::Fin(FinSummary {
                original_sha256: [0u8; 32],
                transformed_sha256: [0u8; 32],
                original_len: 10,
                transformed_len: 10,
            }))
            .await;
        assert!(matches!(result, Err(TransferError::IncompleteAtFin)));
        Ok(())
    }
}

//! End-to-end streaming transfer through the Goal 1 virtual optical channel
//! (`docs/08_IMPLEMENTATION_GOALS.md` Goal 5 exit gate): `FileSender` schedules blocks,
//! `otx_testkit::simulate` applies loss/duplication, and `FileReceiver` verifies and commits —
//! at 1 KiB, 1 MiB, 100 MiB, and sparse-like file sizes, under 20% drop / 10% duplicate rates,
//! and with a destination disk-full failure handled safely.
//!
//! No wire framing, encryption, or session orchestration exists yet (Goals 3-4 cover the control
//! link and crypto separately); this test carries `[u32 BE block index][plaintext bytes]` as a
//! stand-in "frame" through the same fault-injection channel used elsewhere, which is enough to
//! exercise the exit gate's actual claim: selective-repeat block scheduling converges and the
//! committed file matches byte-for-byte under loss and duplication.

use otx_protocol::BlockIndex;
use otx_storage::{AcceptedFile, CollisionPolicy, FilesystemReceiveStorage, StorageError};
use otx_testkit::{ChannelFaults, simulate};
use otx_transfer::{FileReceiver, FileSender, FinSummary, IncomingBlockEvent, ReceiveOutcome};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const MAX_ROUNDS: u32 = 100;

fn encode_wire_block(index: BlockIndex, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + bytes.len());
    out.extend_from_slice(&index.0.to_be_bytes());
    out.extend_from_slice(bytes);
    out
}

fn decode_wire_block(frame: &[u8]) -> Option<(BlockIndex, Vec<u8>)> {
    let (index_bytes, payload) = frame.split_at_checked(4)?;
    let index = u32::from_be_bytes(index_bytes.try_into().ok()?);
    Some((BlockIndex(index), payload.to_vec()))
}

fn offer(
    destination_dir: std::path::PathBuf,
    stream_uuid: otx_protocol::StreamUuid,
    original_len: u64,
    block_size: u32,
    block_count: u32,
    final_block_len: u32,
) -> AcceptedFile {
    AcceptedFile {
        destination_dir,
        stream_uuid,
        sanitized_name: "payload.bin".to_owned(),
        manifest_hash: [9u8; 32],
        original_len,
        transformed_len: original_len,
        block_size,
        block_count,
        final_block_len,
        resume_capability_hash: [8u8; 32],
        accepted_at_unix_ms: 1_000,
    }
}

/// Runs a full sender→lossy-channel→receiver transfer of `source_path` to completion, then
/// asserts the committed file matches the source byte-for-byte.
async fn transfer_and_verify(
    source_path: std::path::PathBuf,
    block_size: u32,
    faults_base_seed: u64,
) -> TestResult {
    let dest_dir = tempfile::tempdir()?;
    let stream_uuid = otx_protocol::StreamUuid::new_random();

    let sender = FileSender::open(source_path.clone(), block_size).await?;
    let block_count = sender.block_count();
    let final_block_len = sender.expected_block_len(BlockIndex(block_count - 1));

    let mut receiver = FileReceiver::offer(
        FilesystemReceiveStorage::new(),
        offer(
            dest_dir.path().to_path_buf(),
            stream_uuid,
            sender.original_len(),
            block_size,
            block_count,
            final_block_len,
        ),
        CollisionPolicy::Reject,
        8,
    )
    .await?;

    let mut sender = sender;
    let mut round: u32 = 0;
    while !sender.is_complete() {
        round += 1;
        assert!(
            round <= MAX_ROUNDS,
            "transfer did not converge within {MAX_ROUNDS} rounds ({} of {block_count} blocks still pending)",
            sender.pending_blocks().count()
        );

        let pending: Vec<BlockIndex> = sender.pending_blocks().collect();
        let mut wire_frames = Vec::with_capacity(pending.len());
        for index in &pending {
            let block = sender.read_block(*index).await?;
            wire_frames.push(encode_wire_block(block.index, &block.bytes));
        }

        let faults = ChannelFaults {
            drop_rate: 0.20,
            duplicate_rate: 0.10,
            seed: faults_base_seed ^ u64::from(round),
            ..ChannelFaults::default()
        };
        let delivered = simulate(&wire_frames, &faults);

        for frame in delivered {
            let Some((index, bytes)) = decode_wire_block(&frame) else {
                continue;
            };
            let outcome = receiver
                .handle_incoming_frame(IncomingBlockEvent::Block { index, bytes })
                .await?;
            if matches!(
                outcome,
                ReceiveOutcome::BlockAccepted { .. } | ReceiveOutcome::BlockAlreadyVerified
            ) {
                sender.mark_acked(index);
            }
        }
    }

    let original_sha256 = sender.compute_sha256().await?;
    let outcome = receiver
        .handle_incoming_frame(IncomingBlockEvent::Fin(FinSummary {
            original_sha256,
            transformed_sha256: original_sha256,
            original_len: sender.original_len(),
            transformed_len: sender.original_len(),
        }))
        .await?;
    let ReceiveOutcome::Committed(committed) = outcome else {
        return Err(format!("expected Committed, got {outcome:?}").into());
    };

    let original_bytes = tokio::fs::read(&source_path).await?;
    let committed_bytes = tokio::fs::read(&committed.final_path).await?;
    assert_eq!(
        committed_bytes, original_bytes,
        "committed file must match the source byte-for-byte"
    );
    Ok(())
}

#[tokio::test]
async fn transfers_a_1_kib_file_under_loss_and_duplication() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source-1kib.bin");
    let content: Vec<u8> = (0..1024u32)
        .map(|i| u8::try_from(i % 251).unwrap_or(0))
        .collect();
    tokio::fs::write(&path, &content).await?;
    transfer_and_verify(path, 128, 1).await
}

#[tokio::test]
async fn transfers_a_1_mib_file_under_loss_and_duplication() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source-1mib.bin");
    let content: Vec<u8> = (0..1024 * 1024u32)
        .map(|i| u8::try_from(i % 251).unwrap_or(0))
        .collect();
    tokio::fs::write(&path, &content).await?;
    transfer_and_verify(path, 64 * 1024, 2).await
}

#[tokio::test]
async fn transfers_a_100_mib_file_under_loss_and_duplication() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source-100mib.bin");
    let chunk: Vec<u8> = (0..64 * 1024u32)
        .map(|i| u8::try_from(i % 251).unwrap_or(0))
        .collect();
    {
        use tokio::io::AsyncWriteExt;
        let mut file = tokio::fs::File::create(&path).await?;
        for _ in 0..(100 * 1024 * 1024 / chunk.len()) {
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
    }
    transfer_and_verify(path, 256 * 1024, 3).await
}

/// "Sparse test files": long runs of zero bytes with a few nonzero markers, exercising blocks
/// that are entirely zero alongside blocks that are not.
#[tokio::test]
async fn transfers_a_sparse_like_file_under_loss_and_duplication() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source-sparse.bin");
    let mut content = vec![0u8; 4 * 1024 * 1024];
    for marker in [0usize, 1_000_000, 2_000_001, 4 * 1024 * 1024 - 1] {
        if let Some(byte) = content.get_mut(marker) {
            *byte = 0xAB;
        }
    }
    tokio::fs::write(&path, &content).await?;
    transfer_and_verify(path, 128 * 1024, 4).await
}

/// A `ReceiveStorage` wrapper that fails every write for one specific block index, simulating a
/// destination running out of disk space partway through (`docs/08_IMPLEMENTATION_GOALS.md` Goal
/// 5 exit gate: "destination disk-full simulation fails safely").
struct DiskFullAtBlock {
    inner: FilesystemReceiveStorage,
    fails_at: BlockIndex,
}

#[async_trait::async_trait]
impl otx_storage::ReceiveStorage for DiskFullAtBlock {
    async fn prepare(
        &self,
        offer: &AcceptedFile,
    ) -> Result<otx_storage::PartialFile, StorageError> {
        self.inner.prepare(offer).await
    }

    async fn write_block(
        &self,
        partial: &otx_storage::PartialFile,
        index: BlockIndex,
        bytes: &[u8],
    ) -> Result<(), StorageError> {
        if index == self.fails_at {
            return Err(StorageError::Io {
                operation: "write_block (simulated disk full)",
                path: partial.partial_path.clone(),
                source: std::io::Error::new(std::io::ErrorKind::StorageFull, "simulated ENOSPC"),
            });
        }
        self.inner.write_block(partial, index, bytes).await
    }

    async fn checkpoint(
        &self,
        partial: &otx_storage::PartialFile,
        journal: &otx_storage::ResumeJournal,
    ) -> Result<(), StorageError> {
        self.inner.checkpoint(partial, journal).await
    }

    async fn commit(
        &self,
        partial: otx_storage::PartialFile,
        verification: otx_storage::VerifiedFile,
    ) -> Result<otx_storage::CommittedFile, StorageError> {
        self.inner.commit(partial, verification).await
    }

    async fn abort(
        &self,
        partial: otx_storage::PartialFile,
        policy: otx_storage::AbortPolicy,
    ) -> Result<(), StorageError> {
        self.inner.abort(partial, policy).await
    }
}

#[tokio::test]
async fn destination_disk_full_fails_safely_without_committing() -> TestResult {
    let dest_dir = tempfile::tempdir()?;
    let stream_uuid = otx_protocol::StreamUuid::new_random();
    let storage = DiskFullAtBlock {
        inner: FilesystemReceiveStorage::new(),
        fails_at: BlockIndex(1),
    };

    let mut receiver = FileReceiver::offer(
        storage,
        offer(dest_dir.path().to_path_buf(), stream_uuid, 12, 4, 3, 4),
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
        .handle_incoming_frame(IncomingBlockEvent::Block {
            index: BlockIndex(1),
            bytes: b"efgh".to_vec(),
        })
        .await;

    assert!(
        result.is_err(),
        "a simulated disk-full write must surface as an error, not succeed silently"
    );
    assert!(
        !dest_dir.path().join("payload.bin").exists(),
        "no file may be committed to the final destination after a failed write"
    );
    Ok(())
}

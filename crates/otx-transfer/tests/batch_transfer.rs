//! End-to-end multi-file batch coordination (`docs/08_IMPLEMENTATION_GOALS.md` Goal 6 exit gate):
//! [`BatchCoordinator`] builds a `BATCH_OFFER` from local files, [`build_batch_accept`] plays the
//! receiver's accept/reject/skip policy, [`BatchCoordinator::apply_accept`] turns that into a
//! worklist, and each accepted stream is driven through a real `FileSender`/`FileReceiver` pair
//! (lossless, direct block delivery — channel fault-tolerance is already covered by
//! `streaming_transfer.rs` and `fec_block_transfer.rs`; this test is about batch orchestration).

use otx_protocol::BlockIndex;
use otx_storage::{
    AcceptedFile, CollisionPolicy as StorageCollisionPolicy, FilesystemReceiveStorage,
};
use otx_transfer::{
    AcceptedStream, BatchCoordinator, FileReceiver, FileSender, FinSummary, IncomingBlockEvent,
    ReceiveOutcome, ReceiverDecision, build_batch_accept,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const fn to_storage_collision_policy(
    policy: otx_protocol::CollisionPolicy,
) -> StorageCollisionPolicy {
    match policy {
        otx_protocol::CollisionPolicy::Rename => StorageCollisionPolicy::Rename,
        otx_protocol::CollisionPolicy::Reject => StorageCollisionPolicy::Reject,
        otx_protocol::CollisionPolicy::ReplaceAfterConfirmation => {
            StorageCollisionPolicy::ReplaceAfterConfirmation
        }
    }
}

/// Sends `stream.source_path` to `dest_dir` over a lossless direct `FileSender`/`FileReceiver`
/// pair, returning the committed file's path.
async fn send_one_stream(
    stream: &AcceptedStream,
    dest_dir: &std::path::Path,
) -> Result<std::path::PathBuf, Box<dyn std::error::Error>> {
    let mut sender = FileSender::open(stream.source_path.clone(), 4096).await?;
    let block_count = sender.block_count();
    let final_block_len = sender.expected_block_len(BlockIndex(block_count - 1));

    let mut receiver = FileReceiver::offer(
        FilesystemReceiveStorage::new(),
        AcceptedFile {
            destination_dir: dest_dir.to_path_buf(),
            stream_uuid: otx_protocol::StreamUuid(uuid::Uuid::from_bytes(stream.stream_uuid)),
            sanitized_name: stream.resolved_display_name.clone().unwrap_or_else(|| {
                stream.source_path.file_name().map_or_else(
                    || "unnamed.bin".to_owned(),
                    |n| n.to_string_lossy().into_owned(),
                )
            }),
            manifest_hash: [0u8; 32],
            original_len: sender.original_len(),
            transformed_len: sender.original_len(),
            block_size: sender.block_size(),
            block_count,
            final_block_len,
            resume_capability_hash: [0u8; 32],
            accepted_at_unix_ms: 1_000,
        },
        to_storage_collision_policy(stream.collision_policy),
        8,
    )
    .await?;

    for i in 0..block_count {
        let index = BlockIndex(i);
        let block = sender.read_block(index).await?;
        let outcome = receiver
            .handle_incoming_frame(IncomingBlockEvent::Block {
                index,
                bytes: block.bytes,
            })
            .await?;
        if matches!(
            outcome,
            ReceiveOutcome::BlockAccepted { .. } | ReceiveOutcome::BlockAlreadyVerified
        ) {
            sender.mark_acked(index);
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
    Ok(committed.final_path)
}

#[tokio::test]
async fn batch_delivers_accepted_files_and_skips_rejected_and_skipped_ones() -> TestResult {
    let source_dir = tempfile::tempdir()?;
    let dest_dir = tempfile::tempdir()?;

    let names_and_sizes = [
        ("keep-a.bin", 5_000usize),
        ("keep-b.bin", 9_000),
        ("drop.bin", 3_000),
        ("skip.bin", 1_000),
    ];
    let mut paths = Vec::new();
    for (name, len) in names_and_sizes {
        let path = source_dir.path().join(name);
        let content: Vec<u8> = (0..len)
            .map(|i| u8::try_from(i % 251).unwrap_or(0))
            .collect();
        tokio::fs::write(&path, &content).await?;
        paths.push(path);
    }

    let (offer, mut coordinator) =
        BatchCoordinator::offer([7u8; 16], &paths, Some("batch note".to_owned()), 0).await?;
    assert_eq!(offer.files.len(), 4);

    let accept = build_batch_accept(&offer, Some(10_000_000), 0, |file| {
        if file.sanitized_display_name == "drop.bin" {
            ReceiverDecision::Reject {
                reason_code: Some(42),
            }
        } else if file.sanitized_display_name == "skip.bin" {
            ReceiverDecision::Skip
        } else {
            ReceiverDecision::Accept {
                collision_policy: otx_protocol::CollisionPolicy::Reject,
                resolved_display_name: None,
            }
        }
    });

    let pending = coordinator.apply_accept(&accept)?;
    assert_eq!(pending.len(), 2);

    for stream in &pending {
        coordinator.mark_started(stream.stream_uuid)?;
        match send_one_stream(stream, dest_dir.path()).await {
            Ok(final_path) => {
                let original = tokio::fs::read(&stream.source_path).await?;
                let committed = tokio::fs::read(&final_path).await?;
                assert_eq!(committed, original);
                coordinator.mark_completed(stream.stream_uuid)?;
            }
            Err(_) => {
                coordinator.mark_failed(stream.stream_uuid)?;
            }
        }
    }

    assert!(coordinator.is_complete());
    let progress = coordinator.progress();
    assert_eq!(progress.total, 4);
    assert_eq!(progress.completed, 2);
    assert_eq!(progress.rejected, 1);
    assert_eq!(progress.skipped, 1);
    assert_eq!(progress.failed, 0);
    assert_eq!(progress.pending, 0);
    assert_eq!(progress.sending, 0);

    // The rejected/skipped files must never have reached the destination directory at all.
    let mut dest_entries = tokio::fs::read_dir(dest_dir.path()).await?;
    let mut committed_names = Vec::new();
    while let Some(entry) = dest_entries.next_entry().await? {
        committed_names.push(entry.file_name().to_string_lossy().into_owned());
    }
    assert_eq!(committed_names.len(), 2);
    assert!(committed_names.iter().any(|n| n == "keep-a.bin"));
    assert!(committed_names.iter().any(|n| n == "keep-b.bin"));

    Ok(())
}

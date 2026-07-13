//! Integration test: kill a `FileReceiver` mid-transfer, restart the process, and resume through
//! the Goal 7 resume protocol (`docs/08_IMPLEMENTATION_GOALS.md` Goal 7 exit gate: "kill receiver
//! after multiple verified blocks, restart, re-pair, and resume").
//!
//! This drives the full stack a real restart would touch: `FileReceiver` writes blocks and
//! checkpoints a `TransferJournalV1` to disk; the receiver value is dropped (simulating the
//! process dying, since all state that survives a real crash is already durable on disk, not held
//! only in memory); a fresh scan via `otx_storage::discover_stale_transfers` finds the interrupted
//! stream; `otx_storage::reconcile_offer_entry` authorizes resuming it against a freshly presented
//! resume capability; and a brand new `FileReceiver` finishes the transfer.

#![allow(
    clippy::indexing_slicing,
    reason = "panicking on an unexpected index is the correct test-failure behavior"
)]

use otx_protocol::{BlockIndex, StreamUuid};
use otx_storage::{
    AcceptedFile, CollisionPolicy, FileFingerprint, FilesystemReceiveStorage, PresentedResumeClaim,
    ReconcileDecision, derive_resume_capability, discover_stale_transfers, reconcile_offer_entry,
};
use otx_transfer::{FileReceiver, FinSummary, IncomingBlockEvent, ReceiveOutcome};
use sha2::{Digest, Sha256};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const RESUME_BINDING_KEY: [u8; 32] = [42u8; 32];
const MANIFEST_HASH: [u8; 32] = [7u8; 32];

fn make_offer(
    destination_dir: std::path::PathBuf,
    stream_uuid: StreamUuid,
    resume_capability_hash: [u8; 32],
) -> AcceptedFile {
    AcceptedFile {
        destination_dir,
        stream_uuid,
        sanitized_name: "resume-target.bin".to_owned(),
        manifest_hash: MANIFEST_HASH,
        original_len: 22,
        transformed_len: 22,
        block_size: 8,
        block_count: 3,
        final_block_len: 6,
        resume_capability_hash,
        accepted_at_unix_ms: 1_000,
    }
}

#[tokio::test]
async fn file_receiver_resumes_after_a_simulated_process_kill() -> TestResult {
    let dir = tempfile::tempdir()?;
    let dest = dir.path().to_path_buf();
    let stream_uuid = StreamUuid::new_random();

    let resume_capability =
        derive_resume_capability(&RESUME_BINDING_KEY, stream_uuid, MANIFEST_HASH)?;
    let resume_capability_hash = resume_capability.sha256_hash();

    let blocks: [&[u8]; 3] = [b"AAAAAAAA", b"BBBBBBBB", b"CCCCCC"];
    let full: Vec<u8> = blocks.concat();
    let digest: [u8; 32] = Sha256::digest(&full).into();

    // --- First process: receive two of three blocks, then "crash". ---
    {
        let offer = make_offer(dest.clone(), stream_uuid, resume_capability_hash);
        let mut receiver = FileReceiver::offer(
            FilesystemReceiveStorage::new(),
            offer,
            CollisionPolicy::Reject,
            1,
        )
        .await?;

        for (index, block) in [(0u32, blocks[0]), (1, blocks[1])] {
            let outcome = receiver
                .handle_incoming_frame(IncomingBlockEvent::Block {
                    index: BlockIndex(index),
                    bytes: block.to_vec(),
                })
                .await?;
            assert!(matches!(outcome, ReceiveOutcome::BlockAccepted { .. }));
        }
        assert_eq!(receiver.verified_transformed_bytes(), 16);

        // Simulate a process kill: no clean shutdown, no FIN, just gone. Every block above was
        // already checkpointed to disk (checkpoint_every = 1), so this is exactly what a real
        // crash leaves behind.
        drop(receiver);
    }

    // --- Restart: discover what was interrupted. ---
    let stale = discover_stale_transfers(&dest).await?;
    assert_eq!(stale.len(), 1);
    assert_eq!(stale[0].stream_uuid, stream_uuid);
    assert_eq!(
        stale[0].journal.verified_blocks,
        vec![BlockIndex(0), BlockIndex(1)]
    );
    assert_eq!(stale[0].journal.verified_transformed_bytes, 16);

    // --- Fresh secure session established; sender re-presents its resume capability. ---
    let claim = PresentedResumeClaim {
        stream_uuid,
        manifest_hash: MANIFEST_HASH,
        presented_capability: resume_capability,
        source_fingerprint: FileFingerprint {
            size: 22,
            modified_unix_seconds: Some(5),
            sample_hash: [3u8; 32],
        },
    };
    let decision = reconcile_offer_entry(&dest, &claim, 2_000).await?;
    let ReconcileDecision::Resume {
        verified_blocks,
        verified_transformed_bytes,
    } = decision
    else {
        return Err("expected reconcile to authorize resume".into());
    };
    assert_eq!(verified_blocks, vec![BlockIndex(0), BlockIndex(1)]);
    assert_eq!(verified_transformed_bytes, 16);

    // --- Second process: a brand new FileReceiver picks up where the first left off. ---
    let mut resumed = FileReceiver::resume(
        FilesystemReceiveStorage::new(),
        &dest,
        stream_uuid,
        CollisionPolicy::Reject,
        1,
    )
    .await?;
    assert_eq!(resumed.verified_transformed_bytes(), 16);

    // Re-delivery of an already-verified block (plausible after a fresh handshake replays some
    // state) must stay idempotent, not be rewritten or double-counted.
    let replay = resumed
        .handle_incoming_frame(IncomingBlockEvent::Block {
            index: BlockIndex(0),
            bytes: blocks[0].to_vec(),
        })
        .await?;
    assert!(matches!(replay, ReceiveOutcome::BlockAlreadyVerified));

    let outcome = resumed
        .handle_incoming_frame(IncomingBlockEvent::Block {
            index: BlockIndex(2),
            bytes: blocks[2].to_vec(),
        })
        .await?;
    assert!(matches!(outcome, ReceiveOutcome::BlockAccepted { .. }));

    let committed_outcome = resumed
        .handle_incoming_frame(IncomingBlockEvent::Fin(FinSummary {
            original_sha256: digest,
            transformed_sha256: digest,
            original_len: full.len() as u64,
            transformed_len: full.len() as u64,
        }))
        .await?;
    let ReceiveOutcome::Committed(committed) = committed_outcome else {
        return Err("expected the resumed transfer to commit".into());
    };

    let on_disk = tokio::fs::read(&committed.final_path).await?;
    assert_eq!(on_disk, full);

    // The journal is removed on commit; nothing resumable is left behind.
    let remaining = discover_stale_transfers(&dest).await?;
    assert!(remaining.is_empty());

    Ok(())
}

#[tokio::test]
async fn reconcile_refuses_resume_when_the_sender_presents_a_stale_capability() -> TestResult {
    let dir = tempfile::tempdir()?;
    let dest = dir.path().to_path_buf();
    let stream_uuid = StreamUuid::new_random();

    let real_capability =
        derive_resume_capability(&RESUME_BINDING_KEY, stream_uuid, MANIFEST_HASH)?;
    let wrong_capability = derive_resume_capability(&[9u8; 32], stream_uuid, MANIFEST_HASH)?;

    let offer = make_offer(dest.clone(), stream_uuid, real_capability.sha256_hash());
    let mut receiver = FileReceiver::offer(
        FilesystemReceiveStorage::new(),
        offer,
        CollisionPolicy::Reject,
        1,
    )
    .await?;
    receiver
        .handle_incoming_frame(IncomingBlockEvent::Block {
            index: BlockIndex(0),
            bytes: b"AAAAAAAA".to_vec(),
        })
        .await?;
    drop(receiver);

    let claim = PresentedResumeClaim {
        stream_uuid,
        manifest_hash: MANIFEST_HASH,
        presented_capability: wrong_capability,
        source_fingerprint: FileFingerprint {
            size: 22,
            modified_unix_seconds: Some(5),
            sample_hash: [3u8; 32],
        },
    };
    let decision = reconcile_offer_entry(&dest, &claim, 2_000).await?;
    assert!(matches!(
        decision,
        ReconcileDecision::RestartFromZero { .. }
    ));

    // The stale, unauthenticated attempt must not have disturbed the still-resumable journal.
    let stale = discover_stale_transfers(&dest).await?;
    assert_eq!(stale.len(), 1);
    assert_eq!(stale[0].journal.verified_blocks, vec![BlockIndex(0)]);

    Ok(())
}

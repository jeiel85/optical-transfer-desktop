//! End-to-end `RaptorQ` block transfer through the Goal 1 virtual optical channel
//! (`docs/08_IMPLEMENTATION_GOALS.md` Goal 6 exit gate): `FileSender` schedules blocks,
//! [`FecBlockSender`] `RaptorQ`-encodes each one (systematic symbols first, then repair symbols
//! once a block is still pending after a round — a stand-in for the receiver's ACK-driven repair
//! request, `docs/03_PROTOCOL_SPECIFICATION.md` §12), `otx_testkit::simulate` applies loss and
//! duplication at the symbol level, [`FecBlockReceiver`] accumulates and recovers each block, and
//! the recovered bytes feed straight into the same `FileReceiver` Goal 5 already exercises.
//!
//! As in `streaming_transfer.rs`, no wire framing, encryption, or session orchestration exists
//! yet; this test carries `[u32 BE block index][u32 BE encoding symbol id][symbol bytes]` as a
//! stand-in "frame". Files here are always nonempty (an empty file's single zero-length block is
//! `FileSender`'s own edge case, covered at the unit level, and Goal 6's own manifest allows
//! skipping FEC below 64 KiB — this test is only about the FEC-symbol scheduling connection).

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use otx_protocol::BlockIndex;
use otx_storage::{AcceptedFile, CollisionPolicy, FilesystemReceiveStorage};
use otx_testkit::{ChannelFaults, simulate};
use otx_transfer::fec_block::{DecodeStatus, Symbol};
use otx_transfer::{
    FecBlockReceiver, FecBlockSender, FileReceiver, FileSender, FinSummary, IncomingBlockEvent,
    ReceiveOutcome,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const MAX_ROUNDS: u32 = 200;
const REPAIR_BATCH_SIZE: u32 = 8;

fn encode_wire_symbol(index: BlockIndex, symbol: &Symbol) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + symbol.data.len());
    out.extend_from_slice(&index.0.to_be_bytes());
    out.extend_from_slice(&symbol.encoding_symbol_id.to_be_bytes());
    out.extend_from_slice(&symbol.data);
    out
}

fn decode_wire_symbol(frame: &[u8]) -> Option<(BlockIndex, Symbol)> {
    let (index_bytes, rest) = frame.split_at_checked(4)?;
    let (esi_bytes, data) = rest.split_at_checked(4)?;
    let index = u32::from_be_bytes(index_bytes.try_into().ok()?);
    let encoding_symbol_id = u32::from_be_bytes(esi_bytes.try_into().ok()?);
    Some((
        BlockIndex(index),
        Symbol {
            encoding_symbol_id,
            data: data.to_vec(),
        },
    ))
}

fn source_symbols_for(block_len: u64, symbol_size: u16) -> u32 {
    u32::try_from(block_len.div_ceil(u64::from(symbol_size)).max(1)).unwrap_or(u32::MAX)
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

/// Produces this round's outgoing wire frames for every still-pending block: systematic symbols
/// first (drained in one shot the first time a block is seen), then a fresh batch of repair
/// symbols on every later round a block is still pending.
async fn produce_round_wire_frames(
    sender: &FileSender,
    fec_senders: &mut HashMap<BlockIndex, FecBlockSender>,
    symbol_size: u16,
) -> Result<Vec<Vec<u8>>, Box<dyn std::error::Error>> {
    let pending: Vec<BlockIndex> = sender.pending_blocks().collect();
    let mut wire_frames = Vec::new();
    for index in &pending {
        if let Entry::Vacant(entry) = fec_senders.entry(*index) {
            let block = sender.read_block(*index).await?;
            entry.insert(FecBlockSender::new(&block.bytes, symbol_size)?);
        }
        let fec_sender = fec_senders
            .get_mut(index)
            .ok_or("fec sender missing right after insertion")?;

        if fec_sender.systematic_exhausted() {
            for symbol in fec_sender.next_repair_symbols(REPAIR_BATCH_SIZE)? {
                wire_frames.push(encode_wire_symbol(*index, &symbol));
            }
        } else {
            while let Some(symbol) = fec_sender.next_systematic_symbol()? {
                wire_frames.push(encode_wire_symbol(*index, &symbol));
            }
        }
    }
    Ok(wire_frames)
}

/// Feeds one round's delivered symbols into each block's [`FecBlockReceiver`], and once a block
/// is recovered, hands it to `FileReceiver` and acknowledges it back to the sender.
async fn absorb_delivered_frames(
    delivered: Vec<Vec<u8>>,
    sender: &mut FileSender,
    receiver: &mut FileReceiver<FilesystemReceiveStorage>,
    fec_receivers: &mut HashMap<BlockIndex, FecBlockReceiver>,
    symbol_size: u16,
) -> Result<(), Box<dyn std::error::Error>> {
    for frame in delivered {
        let Some((index, symbol)) = decode_wire_symbol(&frame) else {
            continue;
        };
        if let Entry::Vacant(entry) = fec_receivers.entry(index) {
            let block_len = u64::from(sender.expected_block_len(index));
            entry.insert(FecBlockReceiver::new(
                source_symbols_for(block_len, symbol_size),
                symbol_size,
                block_len,
            )?);
        }
        let Some(fec_receiver) = fec_receivers.get_mut(&index) else {
            continue;
        };
        let Ok(status) = fec_receiver.receive(symbol) else {
            continue;
        };
        if status == DecodeStatus::Complete {
            let bytes = fec_receiver
                .recover()?
                .ok_or("Complete status must imply recoverable bytes")?;
            let outcome = receiver
                .handle_incoming_frame(IncomingBlockEvent::Block { index, bytes })
                .await?;
            if matches!(
                outcome,
                ReceiveOutcome::BlockAccepted { .. } | ReceiveOutcome::BlockAlreadyVerified
            ) {
                sender.mark_acked(index);
            }
            fec_receivers.remove(&index);
        }
    }
    Ok(())
}

/// Runs a full sender -> `RaptorQ` -> lossy-channel -> `RaptorQ` -> receiver transfer of
/// `source_path` to completion, then asserts the committed file matches the source byte-for-byte.
async fn transfer_and_verify(
    source_path: std::path::PathBuf,
    block_size: u32,
    symbol_size: u16,
    drop_rate: f64,
    duplicate_rate: f64,
    faults_base_seed: u64,
) -> TestResult {
    let dest_dir = tempfile::tempdir()?;
    let stream_uuid = otx_protocol::StreamUuid::new_random();

    let mut sender = FileSender::open(source_path.clone(), block_size).await?;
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

    let mut fec_senders: HashMap<BlockIndex, FecBlockSender> = HashMap::new();
    let mut fec_receivers: HashMap<BlockIndex, FecBlockReceiver> = HashMap::new();

    let mut round: u32 = 0;
    while !sender.is_complete() {
        round += 1;
        assert!(
            round <= MAX_ROUNDS,
            "transfer did not converge within {MAX_ROUNDS} rounds ({} of {block_count} blocks still pending)",
            sender.pending_blocks().count()
        );

        let wire_frames = produce_round_wire_frames(&sender, &mut fec_senders, symbol_size).await?;
        let faults = ChannelFaults {
            drop_rate,
            duplicate_rate,
            seed: faults_base_seed ^ u64::from(round),
            ..ChannelFaults::default()
        };
        let delivered = simulate(&wire_frames, &faults);
        absorb_delivered_frames(
            delivered,
            &mut sender,
            &mut receiver,
            &mut fec_receivers,
            symbol_size,
        )
        .await?;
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

fn deterministic_content(len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| u8::try_from(i % 251).unwrap_or(0))
        .collect()
}

#[tokio::test]
async fn transfers_a_small_multi_block_file_under_moderate_erasure() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source-small.bin");
    tokio::fs::write(&path, deterministic_content(4096)).await?;
    // 4 blocks of 1024 bytes, 16 symbols/block.
    transfer_and_verify(path, 1024, 64, 0.2, 0.1, 1).await
}

#[tokio::test]
async fn transfers_a_larger_multi_block_file_under_moderate_erasure() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source-larger.bin");
    tokio::fs::write(&path, deterministic_content(64 * 1024)).await?;
    // 8 blocks of 8 KiB, 64 symbols/block.
    transfer_and_verify(path, 8 * 1024, 128, 0.2, 0.1, 2).await
}

/// A high, 50% systematic-symbol erasure rate that the first round's systematic symbols alone
/// cannot survive for every block; recovery must come from repair symbols requested over several
/// subsequent rounds (`docs/08_IMPLEMENTATION_GOALS.md` Goal 6 exit gate: "`RaptorQ` recovers from
/// configured symbol erasure rates").
#[tokio::test]
async fn recovers_under_high_erasure_using_repair_symbols_across_rounds() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source-high-erasure.bin");
    tokio::fs::write(&path, deterministic_content(16 * 1024)).await?;
    // 4 blocks of 4 KiB, 64 symbols/block, 50% drop with no duplication.
    transfer_and_verify(path, 4 * 1024, 64, 0.5, 0.0, 3).await
}

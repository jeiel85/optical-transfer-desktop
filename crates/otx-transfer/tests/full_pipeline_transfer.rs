//! Full Goal 6 pipeline, composed end-to-end (`docs/03_PROTOCOL_SPECIFICATION.md` §10): sample
//! compressibility, compress into a spool, `RaptorQ`-encode each block of the transformed stream,
//! carry symbols across a lossy virtual channel, recover each block, reassemble, and decompress
//! back to the original bytes — proving the compression and FEC layers already tested in
//! isolation (`compression.rs`'s unit tests, `fec_block_transfer.rs`) actually compose.
//!
//! As in the other integration tests here, no wire framing, encryption, or session orchestration
//! exists yet; this carries `[u32 BE block index][u32 BE encoding symbol id][symbol bytes]` as a
//! stand-in "frame" over `otx_testkit::simulate`.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use otx_protocol::BlockIndex;
use otx_storage::{AcceptedFile, CollisionPolicy, FilesystemReceiveStorage};
use otx_testkit::{ChannelFaults, simulate};
use otx_transfer::compression::{compress_to_spool, decompress_from_spool, sample_compressibility};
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
    transformed_len: u64,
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
        transformed_len,
        block_size,
        block_count,
        final_block_len,
        resume_capability_hash: [8u8; 32],
        accepted_at_unix_ms: 1_000,
    }
}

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

#[tokio::test]
async fn compresses_raptorq_encodes_and_recovers_a_highly_compressible_file() -> TestResult {
    let work_dir = tempfile::tempdir()?;
    let dest_dir = tempfile::tempdir()?;

    // Step 1-2: a highly compressible source (docs/03 §10 steps 1-2).
    let source_path = work_dir.path().join("original.bin");
    let content = vec![0x37u8; 200_000];
    tokio::fs::write(&source_path, &content).await?;

    let sample =
        sample_compressibility(&source_path, otx_transfer::compression::MAX_SAMPLE_BYTES).await?;
    assert!(sample.meets_savings_threshold(otx_transfer::compression::MIN_SAVINGS_RATIO));

    // Step 3: compress into a local spool (docs/03 §10 step 3).
    let spool_path = work_dir.path().join("spool.zst");
    let original_len = u64::try_from(content.len())?;
    let spool = compress_to_spool(
        &source_path,
        &spool_path,
        otx_transfer::compression::DEFAULT_LEVEL,
        original_len,
        true,
    )
    .await?;
    assert!(
        spool.transformed_len < original_len,
        "a highly compressible file must shrink"
    );

    // Steps 6-7: split the transformed (compressed) stream into blocks and RaptorQ-encode each.
    let block_size = 4096u32;
    let symbol_size = 128u16;
    let stream_uuid = otx_protocol::StreamUuid::new_random();

    let mut sender = FileSender::open(spool_path.clone(), block_size).await?;
    let block_count = sender.block_count();
    let final_block_len = sender.expected_block_len(BlockIndex(block_count - 1));

    let mut receiver = FileReceiver::offer(
        FilesystemReceiveStorage::new(),
        offer(
            dest_dir.path().to_path_buf(),
            stream_uuid,
            original_len,
            spool.transformed_len,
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
            "transfer did not converge within {MAX_ROUNDS} rounds"
        );
        let wire_frames = produce_round_wire_frames(&sender, &mut fec_senders, symbol_size).await?;
        let faults = ChannelFaults {
            drop_rate: 0.2,
            duplicate_rate: 0.1,
            seed: 0x2A ^ u64::from(round),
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

    let transformed_sha256_check = sender.compute_sha256().await?;
    assert_eq!(
        transformed_sha256_check, spool.transformed_sha256,
        "the transformed (compressed) stream fed to FileSender must match what compress_to_spool reported"
    );

    let outcome = receiver
        .handle_incoming_frame(IncomingBlockEvent::Fin(FinSummary {
            original_sha256: spool.transformed_sha256,
            transformed_sha256: spool.transformed_sha256,
            original_len: spool.transformed_len,
            transformed_len: spool.transformed_len,
        }))
        .await?;
    let ReceiveOutcome::Committed(committed) = outcome else {
        return Err(format!("expected Committed, got {outcome:?}").into());
    };

    // The committed file holds the TRANSFORMED (still compressed) bytes; byte-for-byte match
    // against the spool proves the FEC layer reconstructed the compressed stream exactly.
    let committed_transformed_bytes = tokio::fs::read(&committed.final_path).await?;
    let spool_bytes = tokio::fs::read(&spool_path).await?;
    assert_eq!(committed_transformed_bytes, spool_bytes);

    // Step: undo compression (the receiver-side mirror of docs/03 §10) and verify against the
    // true original bytes/length.
    let final_output_path = work_dir.path().join("recovered-original.bin");
    let decompressed = decompress_from_spool(&committed.final_path, &final_output_path).await?;
    assert_eq!(decompressed.original_len, original_len);

    let recovered_bytes = tokio::fs::read(&final_output_path).await?;
    assert_eq!(recovered_bytes, content);

    Ok(())
}

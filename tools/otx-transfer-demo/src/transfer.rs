//! Batch offer/accept, manifest, block+FEC data transfer, and completion — the real
//! `otx-transfer`/`otx-fec`/`otx-storage` pipeline driven end to end
//! (`docs/03_PROTOCOL_SPECIFICATION.md` §9-16).
//!
//! One simplification from the real product: this demo transfers exactly one file per run in one
//! direction (matching `docs/08_IMPLEMENTATION_GOALS.md` Goal 5's own original one-way scope).
//!
//! [`DataPlane`] selects where `DATA`/`REPAIR` frames travel; every other frame type always
//! travels over the named-pipe transport regardless (see `crate::optical`'s module doc for why).
//! Under [`DataPlane::Pipe`], the reverse-channel `ACK`/repair-request loop is skipped entirely,
//! since a named pipe never drops bytes — every systematic symbol always arrives, so no block ever
//! needs a repair symbol. Under [`DataPlane::Optical`], a real camera genuinely can miss a
//! displayed frame, so repair symbols are actually sent and actually needed.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::error::Error;
use std::path::{Path, PathBuf};

use otx_protocol::{
    BatchAcceptPayload, BatchOfferPayload, CollisionPolicy as WireCollisionPolicy,
    CompletionStatus, CompressionSpec, DataSymbolPayload, FEC_SCHEME_RAPTORQ, FecSpec,
    FinAckPayload, FinPayload, FrameFlags, FrameLimits, FrameSequence, FrameType, ManifestPayload,
    OutboundFrame, ParsedFrame, SessionId,
};
use otx_session::handshake::Role;
use otx_session::secure_handshake::SecureMaterial;
use otx_storage::{AcceptedFile, CollisionPolicy, FilesystemReceiveStorage};
use otx_transfer::compression::{
    DEFAULT_LEVEL, MAX_SAMPLE_BYTES, MIN_SAVINGS_RATIO, compress_to_spool, decompress_from_spool,
    sample_compressibility,
};
use otx_transfer::fec_block::DecodeStatus;
use otx_transfer::{
    BatchCoordinator, FecBlockReceiver, FecBlockSender, FileReceiver, FileSender, FinSummary,
    IncomingBlockEvent, ReceiveOutcome, ReceiverDecision, build_batch_accept,
};

use crate::aad::frame_aad;
use crate::optical::{OPTICAL_BLOCK_SIZE, OPTICAL_SYMBOL_SIZE, OpticalCapture, OpticalDisplay};
use crate::transport::{FrameReader, FrameWriter};

/// Fixed block size for the named-pipe data plane (`docs/03` §10 default).
pub(crate) const BLOCK_SIZE: u32 = 256 * 1024;
/// Fixed `RaptorQ` symbol size for the named-pipe data plane, comfortably under one frame's usable
/// payload (`FrameLimits::hard_cap` is 4096 bytes total; 16-byte `DataSymbolPayload` prefix,
/// 16-byte AEAD tag, and the 48-byte header plus 4-byte CRC leave well over 1024 bytes of
/// headroom).
pub(crate) const SYMBOL_SIZE: u16 = 1024;

/// Where `DATA`/`REPAIR` frames travel; every other frame type always uses the named pipe.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DataPlane {
    /// Named pipe, same as every other frame type (this crate's original transport).
    Pipe,
    /// Live camera + QR display. The receiver's camera identifier is a separate parameter to
    /// [`run_as_receiver`] (unused by [`run_as_sender`], which only opens a display window).
    Optical,
}

impl DataPlane {
    const fn block_and_symbol_size(self) -> (u32, u16) {
        match self {
            Self::Pipe => (BLOCK_SIZE, SYMBOL_SIZE),
            Self::Optical => (OPTICAL_BLOCK_SIZE, OPTICAL_SYMBOL_SIZE),
        }
    }
}

/// Bundles the handshake outcome fields every transfer-phase function needs, so adding a new
/// per-run option (such as [`DataPlane`]) does not keep growing each function's argument count.
pub(crate) struct SessionContext<'a> {
    /// Transcript-bound key material for sealing/opening every frame.
    pub(crate) material: &'a SecureMaterial,
    /// This endpoint's elected role.
    pub(crate) local_role: Role,
    /// The session identifier both endpoints derived.
    pub(crate) session_id: SessionId,
}

struct EncryptedIo<'a> {
    material: &'a SecureMaterial,
    local_role: Role,
    session_id: SessionId,
    next_sequence: u32,
}

impl<'a> EncryptedIo<'a> {
    const fn new(material: &'a SecureMaterial, local_role: Role, session_id: SessionId) -> Self {
        // Sequence 1 was used for KEY_CONFIRM (`crate::handshake`); every later frame continues
        // this endpoint's single monotonically increasing outbound sequence.
        Self {
            material,
            local_role,
            session_id,
            next_sequence: 2,
        }
    }

    /// Encrypts `plaintext` into a fully-formed outbound frame without transmitting it, so the
    /// caller can choose which transport carries it (`crate::optical::OpticalDisplay` for the
    /// optical data plane, or [`FrameWriter`] otherwise).
    fn seal_frame(
        &mut self,
        frame_type: FrameType,
        stream_id: u32,
        plaintext: &[u8],
    ) -> Result<OutboundFrame, Box<dyn Error>> {
        let sequence = self.next_sequence;
        self.next_sequence += 1;
        let aad = frame_aad(self.session_id, frame_type, sequence);
        let ciphertext = self
            .material
            .seal(self.local_role, sequence, &aad, plaintext)?;
        Ok(OutboundFrame {
            frame_type,
            flags: FrameFlags::default().with(FrameFlags::ENCRYPTED),
            session_id: self.session_id,
            stream_id,
            sequence: FrameSequence(sequence),
            ack_sequence: FrameSequence(0),
            payload: ciphertext,
        })
    }

    async fn send(
        &mut self,
        writer: &mut FrameWriter,
        limits: FrameLimits,
        frame_type: FrameType,
        stream_id: u32,
        plaintext: &[u8],
    ) -> Result<(), Box<dyn Error>> {
        let frame = self.seal_frame(frame_type, stream_id, plaintext)?;
        writer.write_frame(&frame, limits).await?;
        Ok(())
    }

    /// Decrypts an already-received frame, regardless of type or origin transport (the caller
    /// inspects `frame_type`/`stream_id`/`plaintext`).
    fn open_parsed(
        &self,
        frame: &ParsedFrame,
    ) -> Result<(FrameType, u32, Vec<u8>), Box<dyn Error>> {
        let sequence = frame.header.sequence.0;
        let aad = frame_aad(self.session_id, frame.header.frame_type, sequence);
        let plaintext = self
            .material
            .open(self.local_role, sequence, &aad, &frame.payload)?;
        Ok((frame.header.frame_type, frame.header.stream_id, plaintext))
    }

    /// Reads and decrypts the next frame from the named-pipe transport, regardless of type (used
    /// for the data-phase loop, which interleaves `DATA` frames with a final `FIN`).
    async fn receive_any(
        &self,
        reader: &mut FrameReader,
        limits: FrameLimits,
    ) -> Result<(FrameType, u32, Vec<u8>), Box<dyn Error>> {
        let frame = reader.read_frame(limits).await?;
        self.open_parsed(&frame)
    }
}

/// Runs the sender side: offers `source_path`, waits for acceptance, prepares (samples/possibly
/// compresses) it, sends its manifest, `RaptorQ`-encodes and sends every block, then sends `FIN`
/// and waits for `FIN_ACK`.
///
/// # Errors
/// Returns an error at any step the peer rejects the offer, a frame fails to
/// encode/decode/transmit/authenticate, or the underlying transfer/compression/FEC machinery
/// fails.
pub(crate) async fn run_as_sender(
    writer: &mut FrameWriter,
    reader: &mut FrameReader,
    limits: FrameLimits,
    session: &SessionContext<'_>,
    source_path: PathBuf,
    data_plane: DataPlane,
) -> Result<(), Box<dyn Error>> {
    let mut io = EncryptedIo::new(session.material, session.local_role, session.session_id);
    let (block_size, symbol_size) = data_plane.block_and_symbol_size();
    let optical_display = match data_plane {
        DataPlane::Pipe => None,
        DataPlane::Optical => {
            println!("Opening optical display window for the data plane...");
            Some(OpticalDisplay::open()?)
        }
    };

    let (offer, stream) =
        offer_and_await_accept(&mut io, writer, reader, limits, &source_path).await?;

    let prepared = prepare_source(&stream.source_path).await?;
    let stream_id = 1u32;
    let mut manifest = build_manifest(
        &offer,
        &stream.source_path,
        &prepared,
        stream_id,
        block_size,
        symbol_size,
    )
    .await?;
    manifest.stream_id = stream_id;
    io.send(
        writer,
        limits,
        FrameType::Manifest,
        stream_id,
        &manifest.encode()?,
    )
    .await?;
    println!(
        "Sent manifest: {} block(s) of {} bytes, symbol size {} ({})",
        manifest.block_count,
        manifest.block_size,
        manifest.symbol_size,
        if prepared.compressed {
            "compressed"
        } else {
            "uncompressed"
        }
    );

    let sender = FileSender::open(prepared.transformed_path.clone(), manifest.block_size).await?;
    {
        let mut sink = optical_display
            .as_ref()
            .map_or_else(|| DataSink::Pipe(&mut *writer), DataSink::Optical);
        for index in 0..sender.block_count() {
            let block = sender.read_block(otx_protocol::BlockIndex(index)).await?;
            send_block_symbols(
                &mut io,
                &mut sink,
                limits,
                stream_id,
                index,
                &block.bytes,
                manifest.symbol_size,
            )
            .await?;
        }
    }
    println!("Sent all {} block(s)", sender.block_count());

    let fin = FinPayload {
        stream_uuid: stream.stream_uuid,
        manifest_hash: manifest.manifest_hash()?,
        original_sha256: manifest.original_sha256,
        transformed_sha256: manifest.transformed_sha256,
        original_length: manifest.original_length,
        transformed_length: manifest.transformed_length,
        sender_completion_monotonic_ms: 0,
        final_repair_epoch: 0,
    };
    io.send(writer, limits, FrameType::Fin, stream_id, &fin.encode()?)
        .await?;

    let (frame_type, _stream_id, plaintext) = io.receive_any(reader, limits).await?;
    expect_frame_type(frame_type, FrameType::FinAck)?;
    let fin_ack = FinAckPayload::decode(&plaintext)?;
    match fin_ack.status {
        CompletionStatus::Committed => {
            println!(
                "Peer committed the file: {} verified logical bytes.",
                fin_ack.committed_logical_bytes
            );
            Ok(())
        }
        other => Err(format!("peer reported non-committed completion status: {other:?}").into()),
    }
}

/// Offers `source_path` as a single-file batch and waits for the peer's acceptance.
///
/// # Errors
/// Returns an error if a frame fails to encode/decode/transmit, or the peer rejects the file.
async fn offer_and_await_accept(
    io: &mut EncryptedIo<'_>,
    writer: &mut FrameWriter,
    reader: &mut FrameReader,
    limits: FrameLimits,
    source_path: &Path,
) -> Result<(BatchOfferPayload, otx_transfer::AcceptedStream), Box<dyn Error>> {
    let mut batch_uuid = [0u8; 16];
    rand::fill(&mut batch_uuid);
    let source_paths = [source_path.to_path_buf()];
    let (offer, mut coordinator) =
        BatchCoordinator::offer(batch_uuid, &source_paths, None, 0).await?;
    println!(
        "Offering batch {} ({} bytes)",
        hex(&offer.batch_uuid),
        offer.total_original_bytes
    );
    io.send(writer, limits, FrameType::BatchOffer, 0, &offer.encode()?)
        .await?;

    let (frame_type, _stream_id, plaintext) = io.receive_any(reader, limits).await?;
    expect_frame_type(frame_type, FrameType::BatchAccept)?;
    let accept = BatchAcceptPayload::decode(&plaintext)?;
    let accepted = coordinator.apply_accept(&accept)?;
    let Some(stream) = accepted.into_iter().next() else {
        return Err("peer rejected the only offered file".into());
    };
    println!("Peer accepted {}", stream.source_path.display());
    Ok((offer, stream))
}

/// Where a single block's `DATA`/`REPAIR` frames go, borrowed only for the duration of the
/// block-sending loop (`crate::optical`'s module doc explains why every other frame type still
/// uses the named pipe unconditionally, even when this is [`Self::Optical`]).
enum DataSink<'a> {
    /// The named pipe.
    Pipe(&'a mut FrameWriter),
    /// The live QR display.
    Optical(&'a OpticalDisplay),
}

impl DataSink<'_> {
    async fn send(
        &mut self,
        frame: &OutboundFrame,
        limits: FrameLimits,
    ) -> Result<(), Box<dyn Error>> {
        match self {
            Self::Pipe(writer) => writer.write_frame(frame, limits).await?,
            Self::Optical(display) => display.show_frame(frame, limits).await?,
        }
        Ok(())
    }
}

/// `RaptorQ`-encodes one block's systematic symbols (plus repair symbols, when sending over
/// [`DataSink::Optical`] — see this module's doc) and sends each as a `DATA`/`REPAIR` frame over
/// `sink`.
async fn send_block_symbols(
    io: &mut EncryptedIo<'_>,
    sink: &mut DataSink<'_>,
    limits: FrameLimits,
    stream_id: u32,
    block_index: u32,
    block_bytes: &[u8],
    symbol_size: u16,
) -> Result<(), Box<dyn Error>> {
    let mut fec_sender = FecBlockSender::new(block_bytes, symbol_size)?;
    let logical_len = u32::try_from(block_bytes.len()).unwrap_or(u32::MAX);
    let mut symbols = Vec::new();
    while let Some(symbol) = fec_sender.next_systematic_symbol()? {
        symbols.push(symbol);
    }
    if matches!(sink, DataSink::Optical(_)) {
        // A real camera can miss a displayed frame; a live optical run genuinely needs
        // repair-symbol headroom, unlike the lossless named pipe.
        let repair_count = (symbols.len() / 4).max(4);
        symbols.extend(fec_sender.next_repair_symbols(u32::try_from(repair_count)?)?);
    }
    for symbol in symbols {
        let data_payload = DataSymbolPayload {
            block_index,
            encoding_symbol_id: symbol.encoding_symbol_id,
            fec_scheme_id: FEC_SCHEME_RAPTORQ,
            source_block_logical_length: logical_len,
            symbol: symbol.data,
        };
        let frame = io.seal_frame(FrameType::Data, stream_id, &data_payload.encode()?)?;
        sink.send(&frame, limits).await?;
    }
    Ok(())
}

/// Runs the receiver side: waits for a batch offer, accepts it, receives the manifest, accumulates
/// and `RaptorQ`-decodes every block, commits the file, and sends `FIN_ACK`.
///
/// # Errors
/// Returns an error at any step a frame fails to encode/decode/transmit/authenticate, or the
/// underlying transfer/compression/FEC/storage machinery fails.
pub(crate) async fn run_as_receiver(
    writer: &mut FrameWriter,
    reader: &mut FrameReader,
    limits: FrameLimits,
    session: &SessionContext<'_>,
    dest_dir: PathBuf,
    data_plane: DataPlane,
    camera_id: Option<String>,
) -> Result<(), Box<dyn Error>> {
    let mut io = EncryptedIo::new(session.material, session.local_role, session.session_id);
    let mut optical_capture = open_optical_capture(data_plane, camera_id).await?;

    let (frame_type, _stream_id, plaintext) = io.receive_any(reader, limits).await?;
    expect_frame_type(frame_type, FrameType::BatchOffer)?;
    let offer = BatchOfferPayload::decode(&plaintext)?;
    println!(
        "Received batch offer {}: {} file(s), {} bytes total",
        hex(&offer.batch_uuid),
        offer.files.len(),
        offer.total_original_bytes
    );
    for file in &offer.files {
        println!(
            "  - {} ({} bytes)",
            file.sanitized_display_name, file.original_byte_size
        );
    }

    let accept = build_batch_accept(&offer, None, 0, |_file| ReceiverDecision::Accept {
        collision_policy: WireCollisionPolicy::Rename,
        resolved_display_name: None,
    });
    io.send(writer, limits, FrameType::BatchAccept, 0, &accept.encode()?)
        .await?;

    let (frame_type, stream_id, plaintext) = io.receive_any(reader, limits).await?;
    expect_frame_type(frame_type, FrameType::Manifest)?;
    let manifest = ManifestPayload::decode(&plaintext)?;
    println!(
        "Received manifest: {} block(s) of {} bytes, symbol size {}",
        manifest.block_count, manifest.block_size, manifest.symbol_size
    );

    let mut receiver = FileReceiver::offer(
        FilesystemReceiveStorage::new(),
        AcceptedFile {
            destination_dir: dest_dir,
            stream_uuid: otx_protocol::StreamUuid(uuid::Uuid::from_bytes(manifest.stream_uuid)),
            sanitized_name: manifest.sanitized_name.clone(),
            manifest_hash: manifest.manifest_hash()?,
            original_len: manifest.original_length,
            transformed_len: manifest.transformed_length,
            block_size: manifest.block_size,
            block_count: manifest.block_count,
            final_block_len: manifest.final_block_len,
            resume_capability_hash: manifest.resume_capability_hash,
            accepted_at_unix_ms: 0,
        },
        CollisionPolicy::Rename,
        8,
    )
    .await?;

    let fin = receive_data_phase(
        &io,
        reader,
        optical_capture.as_mut(),
        limits,
        stream_id,
        &manifest,
        &mut receiver,
    )
    .await?;

    let outcome = receiver
        .handle_incoming_frame(IncomingBlockEvent::Fin(FinSummary {
            original_sha256: fin.original_sha256,
            transformed_sha256: fin.transformed_sha256,
            original_len: fin.original_length,
            transformed_len: fin.transformed_length,
        }))
        .await?;
    let ReceiveOutcome::Committed(committed) = outcome else {
        return Err(format!("expected Committed, got {outcome:?}").into());
    };

    if let CompressionSpec::Zstd { .. } = manifest.compression {
        undo_compression(&committed.final_path, &manifest).await?;
    }
    println!("Committed and verified: {}", committed.final_path.display());

    let fin_ack = FinAckPayload {
        stream_uuid: manifest.stream_uuid,
        manifest_hash: manifest.manifest_hash()?,
        status: CompletionStatus::Committed,
        verified_original_sha256: Some(manifest.original_sha256),
        committed_logical_bytes: manifest.original_length,
        error_code: None,
        receiver_commit_monotonic_ms: 0,
    };
    io.send(
        writer,
        limits,
        FrameType::FinAck,
        stream_id,
        &fin_ack.encode()?,
    )
    .await?;

    Ok(())
}

/// Opens the receiver's optical capture, if `data_plane` calls for one.
///
/// # Errors
/// Returns an error if `data_plane` is [`DataPlane::Optical`] and `camera_id` is `None`, or if
/// opening the camera fails.
async fn open_optical_capture(
    data_plane: DataPlane,
    camera_id: Option<String>,
) -> Result<Option<OpticalCapture>, Box<dyn Error>> {
    match data_plane {
        DataPlane::Pipe => Ok(None),
        DataPlane::Optical => {
            let camera_id = camera_id
                .ok_or("--camera is required for the receiver when --data-plane optical is used")?;
            println!("Opening camera \"{camera_id}\" for the optical data plane...");
            Ok(Some(OpticalCapture::open(&camera_id).await?))
        }
    }
}

/// Reads `DATA`/`REPAIR` frames for `stream_id`, accumulating and `RaptorQ`-decoding each block
/// through a [`FecBlockReceiver`] and handing recovered blocks to `receiver`, until `FIN` arrives.
///
/// When `optical` is `Some`, `DATA`/`REPAIR` frames are captured live from the camera instead of
/// the named pipe; `FIN` still always arrives over the named pipe (`crate::optical`'s module doc
/// explains why), so this drains the optical capture until every block in `manifest` is complete
/// and only then reads `FIN` from `reader`.
async fn receive_data_phase(
    io: &EncryptedIo<'_>,
    reader: &mut FrameReader,
    mut optical: Option<&mut OpticalCapture>,
    limits: FrameLimits,
    stream_id: u32,
    manifest: &ManifestPayload,
    receiver: &mut FileReceiver<FilesystemReceiveStorage>,
) -> Result<FinPayload, Box<dyn Error>> {
    let mut fec_receivers: HashMap<u32, FecBlockReceiver> = HashMap::new();
    let mut completed_blocks: u32 = 0;
    loop {
        let (frame_type, incoming_stream_id, plaintext) =
            if let Some(capture) = optical.as_deref_mut() {
                if completed_blocks >= manifest.block_count {
                    break;
                }
                let parsed = capture.capture_next_frame(limits).await?;
                io.open_parsed(&parsed)?
            } else {
                io.receive_any(reader, limits).await?
            };
        if incoming_stream_id != stream_id {
            continue;
        }
        match frame_type {
            FrameType::Data | FrameType::Repair => {
                let data_payload = DataSymbolPayload::decode(&plaintext)?;
                let block_len = block_logical_length(manifest, data_payload.block_index);
                if let Entry::Vacant(entry) = fec_receivers.entry(data_payload.block_index) {
                    entry.insert(FecBlockReceiver::new(
                        source_symbols_for(block_len, manifest.symbol_size),
                        manifest.symbol_size,
                        block_len,
                    )?);
                }
                let Some(fec_receiver) = fec_receivers.get_mut(&data_payload.block_index) else {
                    continue;
                };
                let symbol = otx_transfer::fec_block::Symbol {
                    encoding_symbol_id: data_payload.encoding_symbol_id,
                    data: data_payload.symbol,
                };
                if fec_receiver.receive(symbol)? == DecodeStatus::Complete {
                    let bytes = fec_receiver
                        .recover()?
                        .ok_or("Complete status must imply recoverable bytes")?;
                    receiver
                        .handle_incoming_frame(IncomingBlockEvent::Block {
                            index: otx_protocol::BlockIndex(data_payload.block_index),
                            bytes,
                        })
                        .await?;
                    fec_receivers.remove(&data_payload.block_index);
                    completed_blocks += 1;
                }
            }
            FrameType::Fin => return Ok(FinPayload::decode(&plaintext)?),
            other => {
                return Err(format!("unexpected frame type during data phase: {other:?}").into());
            }
        }
    }
    let (frame_type, _stream_id, plaintext) = io.receive_any(reader, limits).await?;
    expect_frame_type(frame_type, FrameType::Fin)?;
    Ok(FinPayload::decode(&plaintext)?)
}

/// Decompresses the committed (still-transformed) file back to the original bytes in place,
/// verifying the result against the manifest's original digest/length before replacing it.
async fn undo_compression(
    final_path: &Path,
    manifest: &ManifestPayload,
) -> Result<(), Box<dyn Error>> {
    let decompressed_path = final_path.with_extension("decompressed");
    let result = decompress_from_spool(final_path, &decompressed_path).await?;
    let digest_matches = result.original_sha256 == manifest.original_sha256;
    let length_matches = result.original_len == manifest.original_length;
    if !digest_matches || !length_matches {
        return Err(
            "decompressed content does not match the manifest's original digest/length".into(),
        );
    }
    tokio::fs::remove_file(final_path).await?;
    tokio::fs::rename(&decompressed_path, final_path).await?;
    Ok(())
}

struct PreparedSource {
    transformed_path: PathBuf,
    transformed_len: u64,
    transformed_sha256: [u8; 32],
    original_len: u64,
    original_sha256: [u8; 32],
    compressed: bool,
}

/// `docs/03` §10 preparation: sample compressibility, and stream into a local spool only if it is
/// genuinely worth it.
async fn prepare_source(source_path: &Path) -> Result<PreparedSource, Box<dyn Error>> {
    let (original_sha256, original_len) = otx_storage::sha256_file(source_path).await?;
    let sample = sample_compressibility(source_path, MAX_SAMPLE_BYTES).await?;

    if sample.meets_savings_threshold(MIN_SAVINGS_RATIO) {
        let spool_path =
            std::env::temp_dir().join(format!("otx-transfer-demo-{}.zst", std::process::id()));
        let spool =
            compress_to_spool(source_path, &spool_path, DEFAULT_LEVEL, original_len, true).await?;
        Ok(PreparedSource {
            transformed_path: spool_path,
            transformed_len: spool.transformed_len,
            transformed_sha256: spool.transformed_sha256,
            original_len,
            original_sha256,
            compressed: true,
        })
    } else {
        Ok(PreparedSource {
            transformed_path: source_path.to_path_buf(),
            transformed_len: original_len,
            transformed_sha256: original_sha256,
            original_len,
            original_sha256,
            compressed: false,
        })
    }
}

async fn build_manifest(
    offer: &BatchOfferPayload,
    original_source_path: &Path,
    prepared: &PreparedSource,
    stream_id: u32,
    block_size: u32,
    symbol_size: u16,
) -> Result<ManifestPayload, Box<dyn Error>> {
    let Some(file_summary) = offer.files.first() else {
        return Err("batch offer has no files".into());
    };
    let sanitized_name = original_source_path.file_name().map_or_else(
        || "unnamed.bin".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );

    let sender = FileSender::open(prepared.transformed_path.clone(), block_size).await?;
    let block_count = sender.block_count();
    let final_block_len = sender.expected_block_len(otx_protocol::BlockIndex(block_count - 1));

    let fingerprint = otx_storage::FileFingerprint::compute(original_source_path).await?;
    let mut resume_capability_hash = [0u8; 32];
    {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(
            b"otx-transfer-demo placeholder resume capability (no real resume in this demo)",
        );
        hasher.update(file_summary.stream_uuid);
        resume_capability_hash.copy_from_slice(&hasher.finalize());
    }

    Ok(ManifestPayload {
        batch_uuid: offer.batch_uuid,
        stream_uuid: file_summary.stream_uuid,
        stream_id,
        sanitized_name,
        original_length: prepared.original_len,
        transformed_length: prepared.transformed_len,
        original_sha256: prepared.original_sha256,
        transformed_sha256: prepared.transformed_sha256,
        compression: if prepared.compressed {
            CompressionSpec::Zstd {
                level: i8::try_from(DEFAULT_LEVEL).unwrap_or(3),
                pledged_source_size: prepared.original_len,
                checksum_enabled: true,
            }
        } else {
            CompressionSpec::None
        },
        fec: FecSpec::RaptorQ {
            object_transfer_length: prepared.transformed_len,
            symbol_size,
            source_blocks: 1,
            sub_blocks: 1,
            symbol_alignment: 1,
        },
        block_size,
        symbol_size,
        block_count,
        final_block_len,
        mime_hint: None,
        modified_at_unix_seconds: fingerprint.modified_unix_seconds,
        source_fingerprint_hash: fingerprint.sample_hash,
        resume_capability_hash,
        manifest_flags: 0,
    })
}

const fn block_logical_length(manifest: &ManifestPayload, block_index: u32) -> u64 {
    if block_index + 1 == manifest.block_count {
        manifest.final_block_len as u64
    } else {
        manifest.block_size as u64
    }
}

fn source_symbols_for(block_len: u64, symbol_size: u16) -> u32 {
    u32::try_from(block_len.div_ceil(u64::from(symbol_size)).max(1)).unwrap_or(u32::MAX)
}

fn expect_frame_type(actual: FrameType, expected: FrameType) -> Result<(), Box<dyn Error>> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!("expected {expected:?} frame, got {actual:?}").into())
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

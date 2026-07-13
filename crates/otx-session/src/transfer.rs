use crate::{Role, SessionError, SessionManager};
use otx_crypto::{decrypt_frame_payload, encrypt_frame_payload};
use otx_protocol::{FIXED_HEADER_LEN, Frame, Header, ManifestPayload};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Computes the SHA-256 hash of a byte slice.
fn sha256_hash(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let out = hasher.finalize();
    let mut res = [0u8; 32];
    res.copy_from_slice(&out);
    res
}

/// Securely decompresses data using Zstd, preventing Zip Bomb / Decompression bomb resource exhaustion.
fn decompress_data_secure(compressed: &[u8], original_size: u64) -> Result<Vec<u8>, SessionError> {
    let mut decoder =
        zstd::Decoder::new(compressed).map_err(|_| SessionError::NegotiationFailed)?;

    // Expansion limit: 10x uncompressed size or min 1MB, hard cap at 50MB
    let limit = std::cmp::min(
        std::cmp::max(original_size * 10, 1024 * 1024),
        50 * 1024 * 1024,
    );

    let mut decompressed = Vec::new();
    {
        let mut limited_reader = (&mut decoder).take(limit);
        limited_reader
            .read_to_end(&mut decompressed)
            .map_err(|_| SessionError::NegotiationFailed)?;
    }

    // Verify if there is still residual unread decompressed data in the decoder stream
    let mut extra = [0u8; 1];
    let decoded_limit_exceeded = decoder.read(&mut extra).unwrap_or(0) > 0;
    if decoded_limit_exceeded {
        // Zip Bomb attack detected! Refuse to allocate more memory and fail.
        return Err(SessionError::NegotiationFailed);
    }

    Ok(decompressed)
}

/// Compresses raw file bytes using Zstandard (level 3).
fn compress_data(data: &[u8]) -> Result<Vec<u8>, SessionError> {
    zstd::bulk::compress(data, 3).map_err(|_| SessionError::NegotiationFailed)
}

/// Helper to serialize the receiver's block reception bitmap.
fn serialize_ack_bitmap(received: &[bool]) -> Vec<u8> {
    let mut bitmap = vec![0u8; (received.len() + 7) / 8];
    for (i, &rec) in received.iter().enumerate() {
        if rec {
            bitmap[i / 8] |= 1 << (i % 8);
        }
    }
    bitmap
}

/// Helper to parse the receiver's block reception bitmap.
fn deserialize_ack_bitmap(bitmap: &[u8], len: usize) -> Vec<bool> {
    let mut received = vec![false; len];
    for i in 0..len {
        let byte_idx = i / 8;
        if byte_idx < bitmap.len() {
            let bit_idx = i % 8;
            if (bitmap[byte_idx] & (1 << bit_idx)) != 0 {
                received[i] = true;
            }
        }
    }
    received
}

/// Orchestrates transmission of a single file.
pub struct FileSender {
    pub file_name: String,
    pub file_data: Vec<u8>,
    pub stream_id: u32,
    pub block_size: usize,
    pub total_blocks: usize,
    pub file_hash: [u8; 32],
    pub manifest_acked: bool,
    pub acked_blocks: Vec<bool>,
    pub fin_acked: bool,
    pub compression_id: u16,
    pub fec_id: u16,
    blocks: Vec<Vec<u8>>,
    fec_blocks: Vec<Vec<Vec<u8>>>,
    tx_frame_sequence: u32,
}

impl FileSender {
    /// Creates a new FileSender, chunking the file data into blocks (compressing and applying FEC if requested).
    pub fn new(
        file_name: String,
        file_data: Vec<u8>,
        stream_id: u32,
        block_size: usize,
        compression_id: u16,
        fec_id: u16,
    ) -> Result<Self, SessionError> {
        let file_hash = sha256_hash(&file_data);

        let transmit_data = if compression_id == 1 {
            compress_data(&file_data)?
        } else {
            file_data.clone()
        };

        let mut blocks = Vec::new();
        for chunk in transmit_data.chunks(block_size) {
            blocks.push(chunk.to_vec());
        }
        let total_blocks = blocks.len();

        let mut fec_blocks = Vec::new();
        if fec_id == 1 {
            for b in &blocks {
                let sym_size = if b.len() >= 128 { 128 } else { 8 };
                let p = otx_fec::encode_block_fec(b, sym_size as u16, 4)
                    .map_err(|_| SessionError::NegotiationFailed)?;
                fec_blocks.push(p);
            }
        }

        Ok(Self {
            file_name,
            file_data,
            stream_id,
            block_size,
            total_blocks,
            file_hash,
            manifest_acked: false,
            acked_blocks: vec![false; total_blocks],
            fin_acked: false,
            compression_id,
            fec_id,
            blocks,
            fec_blocks,
            tx_frame_sequence: 10, // Start data sequences after handshake control sequences
        })
    }

    /// Builds next outstanding frames to be sent within a window (e.g. up to 8 parallel blocks).
    pub fn build_outgoing_frames(
        &mut self,
        session: &SessionManager,
        window_size: usize,
    ) -> Result<Vec<Frame>, SessionError> {
        let derived = session
            .derived_keys
            .as_ref()
            .ok_or(SessionError::InvalidTransition)?;
        let sid = session.session_id.ok_or(SessionError::InvalidTransition)?;

        let prefix = match session.role.ok_or(SessionError::InvalidTransition)? {
            Role::A => &derived.nonce_prefix_a_to_b,
            Role::B => &derived.nonce_prefix_b_to_a,
        };

        let mut frames = Vec::new();

        // 1. Send Manifest until it is acknowledged
        if !self.manifest_acked {
            let manifest = ManifestPayload {
                format_version: 1,
                batch_id: [0xAA; 16],
                file_id: [0xBB; 16],
                stream_id: self.stream_id,
                file_name: self.file_name.clone(),
                file_size: self.file_data.len() as u64,
                block_size: self.block_size as u64,
                file_hash: self.file_hash,
                compression_id: self.compression_id,
                fec_id: self.fec_id,
                total_blocks: self.total_blocks as u32,
            };
            let plain_payload = manifest.serialize()?;

            self.tx_frame_sequence += 1;
            let header = Header {
                version_major: 1,
                version_minor: 0,
                frame_type_raw: 0x12, // Manifest
                flags: otx_protocol::flags::ENCRYPTED,
                session_id: sid,
                stream_id: self.stream_id,
                sequence: self.tx_frame_sequence,
                ack_sequence: 0,
                payload_len: (plain_payload.len() + 16) as u16,
                header_len: FIXED_HEADER_LEN as u16,
            };

            let mut header_buf = [0u8; 48];
            header.serialize(&mut header_buf);

            let ciphertext = encrypt_frame_payload(
                &derived.key_a_to_b, // Traffic keys (not confirm_key)
                prefix,
                self.tx_frame_sequence,
                &header_buf,
                &plain_payload,
            )?;

            frames.push(Frame {
                header,
                payload: ciphertext,
            });
            return Ok(frames);
        }

        // 2. If all blocks are acknowledged, send FIN
        let all_blocks_acked = self.acked_blocks.iter().all(|&acked| acked);
        if all_blocks_acked {
            if !self.fin_acked {
                self.tx_frame_sequence += 1;
                let header = Header {
                    version_major: 1,
                    version_minor: 0,
                    frame_type_raw: 0x30, // Fin
                    flags: otx_protocol::flags::ENCRYPTED | otx_protocol::flags::FINAL,
                    session_id: sid,
                    stream_id: self.stream_id,
                    sequence: self.tx_frame_sequence,
                    ack_sequence: 0,
                    payload_len: (32 + 16) as u16, // file_hash (32) + AEAD tag (16)
                    header_len: FIXED_HEADER_LEN as u16,
                };

                let mut header_buf = [0u8; 48];
                header.serialize(&mut header_buf);

                let ciphertext = encrypt_frame_payload(
                    &derived.key_a_to_b,
                    prefix,
                    self.tx_frame_sequence,
                    &header_buf,
                    &self.file_hash,
                )?;

                frames.push(Frame {
                    header,
                    payload: ciphertext,
                });
            }
            return Ok(frames);
        }

        // 3. Send outstanding data blocks in window
        let mut sent_count = 0;
        for i in 0..self.total_blocks {
            if !self.acked_blocks[i] {
                if self.fec_id == 1 {
                    // Send RaptorQ FEC Packets for block i
                    for (pkt_idx, pkt) in self.fec_blocks[i].iter().enumerate() {
                        // Plaintext layout: block_index (4-byte BE) + packet_index (4-byte BE) + packet_data
                        let mut plain = Vec::with_capacity(8 + pkt.len());
                        plain.extend_from_slice(&(i as u32).to_be_bytes());
                        plain.extend_from_slice(&(pkt_idx as u32).to_be_bytes());
                        plain.extend_from_slice(pkt);

                        self.tx_frame_sequence += 1;
                        let header = Header {
                            version_major: 1,
                            version_minor: 0,
                            frame_type_raw: 0x20, // Data
                            flags: otx_protocol::flags::ENCRYPTED | otx_protocol::flags::FEC,
                            session_id: sid,
                            stream_id: self.stream_id,
                            sequence: self.tx_frame_sequence,
                            ack_sequence: 0,
                            payload_len: (plain.len() + 16) as u16,
                            header_len: FIXED_HEADER_LEN as u16,
                        };

                        let mut header_buf = [0u8; 48];
                        header.serialize(&mut header_buf);

                        let ciphertext = encrypt_frame_payload(
                            &derived.key_a_to_b,
                            prefix,
                            self.tx_frame_sequence,
                            &header_buf,
                            &plain,
                        )?;

                        frames.push(Frame {
                            header,
                            payload: ciphertext,
                        });
                    }
                } else {
                    // Raw data frame (non-FEC)
                    let mut plain = Vec::with_capacity(4 + self.blocks[i].len());
                    plain.extend_from_slice(&(i as u32).to_be_bytes());
                    plain.extend_from_slice(&self.blocks[i]);

                    self.tx_frame_sequence += 1;
                    let header = Header {
                        version_major: 1,
                        version_minor: 0,
                        frame_type_raw: 0x20, // Data
                        flags: otx_protocol::flags::ENCRYPTED,
                        session_id: sid,
                        stream_id: self.stream_id,
                        sequence: self.tx_frame_sequence,
                        ack_sequence: 0,
                        payload_len: (plain.len() + 16) as u16,
                        header_len: FIXED_HEADER_LEN as u16,
                    };

                    let mut header_buf = [0u8; 48];
                    header.serialize(&mut header_buf);

                    let ciphertext = encrypt_frame_payload(
                        &derived.key_a_to_b,
                        prefix,
                        self.tx_frame_sequence,
                        &header_buf,
                        &plain,
                    )?;

                    frames.push(Frame {
                        header,
                        payload: ciphertext,
                    });
                }

                sent_count += 1;
                if sent_count >= window_size {
                    break;
                }
            }
        }

        Ok(frames)
    }

    /// Processes an incoming feedback frame from the receiver.
    pub fn handle_incoming_feedback(
        &mut self,
        session: &SessionManager,
        frame: &Frame,
    ) -> Result<(), SessionError> {
        let derived = session
            .derived_keys
            .as_ref()
            .ok_or(SessionError::InvalidTransition)?;
        let prefix = match session.role.ok_or(SessionError::InvalidTransition)? {
            Role::A => &derived.nonce_prefix_b_to_a, // Peer's prefix
            Role::B => &derived.nonce_prefix_a_to_b,
        };

        let mut header_buf = [0u8; 48];
        frame.header.serialize(&mut header_buf);

        let decrypted = decrypt_frame_payload(
            &derived.key_b_to_a, // Received keys
            prefix,
            frame.header.sequence,
            &header_buf,
            &frame.payload,
        )?;

        let frame_type = frame
            .header
            .frame_type()
            .map_err(|_| SessionError::Protocol(otx_protocol::ProtocolError::UnsupportedFrame))?;
        match frame_type {
            otx_protocol::FrameType::Ack => {
                if !self.manifest_acked {
                    self.manifest_acked = true;
                }

                if decrypted.is_empty() {
                    return Ok(());
                }

                // Parse bitmap in feedback payload
                let bitmap = deserialize_ack_bitmap(&decrypted, self.total_blocks);
                for i in 0..self.total_blocks {
                    if bitmap[i] {
                        self.acked_blocks[i] = true;
                    }
                }
            }
            otx_protocol::FrameType::FinAck => {
                self.fin_acked = true;
            }
            _ => {}
        }

        Ok(())
    }
}

/// Orchestrates reception and verification of a single file.
pub struct FileReceiver {
    pub stream_id: u32,
    pub output_dir: PathBuf,
    pub manifest: Option<ManifestPayload>,
    pub received_blocks: Vec<Option<Vec<u8>>>,
    pub finished: bool,
    fec_decoders: Option<Vec<Option<otx_fec::RaptorqBlockDecoder>>>,
    tx_frame_sequence: u32,
    temp_file_path: Option<PathBuf>,
    final_file_path: Option<PathBuf>,
}

impl FileReceiver {
    /// Creates a new FileReceiver, establishing output directory paths.
    pub fn new(stream_id: u32, output_dir: PathBuf) -> Self {
        Self {
            stream_id,
            output_dir,
            manifest: None,
            received_blocks: Vec::new(),
            finished: false,
            fec_decoders: None,
            tx_frame_sequence: 50, // High starting sequence to avoid nonce collisions
            temp_file_path: None,
            final_file_path: None,
        }
    }

    /// Handles incoming data, manifest, or fin frames, and generates feedback frame (ACK / FIN_ACK).
    pub fn handle_incoming_frame(
        &mut self,
        session: &SessionManager,
        frame: &Frame,
    ) -> Result<Option<Frame>, SessionError> {
        let derived = session
            .derived_keys
            .as_ref()
            .ok_or(SessionError::InvalidTransition)?;
        let sid = session.session_id.ok_or(SessionError::InvalidTransition)?;

        let rx_prefix = match session.role.ok_or(SessionError::InvalidTransition)? {
            Role::A => &derived.nonce_prefix_b_to_a, // Peer's prefix
            Role::B => &derived.nonce_prefix_a_to_b,
        };
        let tx_prefix = match session.role.ok_or(SessionError::InvalidTransition)? {
            Role::A => &derived.nonce_prefix_a_to_b,
            Role::B => &derived.nonce_prefix_b_to_a,
        };

        let mut header_buf = [0u8; 48];
        frame.header.serialize(&mut header_buf);

        let decrypted = decrypt_frame_payload(
            &derived.key_a_to_b,
            rx_prefix,
            frame.header.sequence,
            &header_buf,
            &frame.payload,
        )?;

        let frame_type = frame
            .header
            .frame_type()
            .map_err(|_| SessionError::Protocol(otx_protocol::ProtocolError::UnsupportedFrame))?;
        match frame_type {
            otx_protocol::FrameType::Manifest => {
                let manifest = ManifestPayload::deserialize(&decrypted)?;

                // PATHGUARD: Prevent directory traversal by sanitizing file name to its basename
                let raw_name = Path::new(&manifest.file_name);
                let safe_name = raw_name
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or(SessionError::NegotiationFailed)?;

                // Prepare save paths
                fs::create_dir_all(&self.output_dir)
                    .map_err(|_| SessionError::InvalidTransition)?;
                self.temp_file_path = Some(self.output_dir.join(format!("{}.tmp", safe_name)));
                self.final_file_path = Some(self.output_dir.join(safe_name));

                if self.manifest.is_none() {
                    self.received_blocks = vec![None; manifest.total_blocks as usize];
                    self.manifest = Some(manifest.clone());

                    if manifest.fec_id == 1 {
                        let mut decs = Vec::new();
                        for _ in 0..manifest.total_blocks {
                            decs.push(None);
                        }
                        self.fec_decoders = Some(decs);
                    }
                }

                // Respond with ACK (containing empty bitmap meaning 'manifest received, ready for blocks')
                self.tx_frame_sequence += 1;
                let resp_header = Header {
                    version_major: 1,
                    version_minor: 0,
                    frame_type_raw: 0x22, // Ack
                    flags: otx_protocol::flags::ENCRYPTED,
                    session_id: sid,
                    stream_id: self.stream_id,
                    sequence: self.tx_frame_sequence,
                    ack_sequence: frame.header.sequence,
                    payload_len: 16, // Empty bitmap AEAD tag overhead only
                    header_len: FIXED_HEADER_LEN as u16,
                };

                let mut resp_header_buf = [0u8; 48];
                resp_header.serialize(&mut resp_header_buf);

                let ciphertext = encrypt_frame_payload(
                    &derived.key_b_to_a,
                    tx_prefix,
                    self.tx_frame_sequence,
                    &resp_header_buf,
                    &[],
                )?;

                Ok(Some(Frame {
                    header: resp_header,
                    payload: ciphertext,
                }))
            }
            otx_protocol::FrameType::Data => {
                let manifest = self
                    .manifest
                    .as_ref()
                    .ok_or(SessionError::InvalidTransition)?;
                if decrypted.len() < 4 {
                    return Err(SessionError::NegotiationFailed);
                }

                let block_idx =
                    u32::from_be_bytes([decrypted[0], decrypted[1], decrypted[2], decrypted[3]])
                        as usize;

                if block_idx < manifest.total_blocks as usize {
                    if manifest.fec_id == 1 {
                        if decrypted.len() < 8 {
                            return Err(SessionError::NegotiationFailed);
                        }
                        let _pkt_idx = u32::from_be_bytes([
                            decrypted[4],
                            decrypted[5],
                            decrypted[6],
                            decrypted[7],
                        ]) as usize;
                        let pkt_data = &decrypted[8..];

                        let decs = self
                            .fec_decoders
                            .as_mut()
                            .ok_or(SessionError::InvalidTransition)?;
                        if decs[block_idx].is_none() {
                            let block_size = if block_idx == (manifest.total_blocks as usize - 1) {
                                let rem = manifest.file_size % manifest.block_size;
                                if rem == 0 { manifest.block_size } else { rem }
                            } else {
                                manifest.block_size
                            };
                            let sym_size = if block_size >= 128 { 128 } else { 8 };
                            decs[block_idx] = Some(otx_fec::RaptorqBlockDecoder::new(
                                block_size,
                                sym_size as u16,
                            ));
                        }

                        if let Some(ref mut dec) = decs[block_idx] {
                            if let Ok(Some(recovered)) = dec.add_packet(pkt_data) {
                                self.received_blocks[block_idx] = Some(recovered);
                            }
                        }
                    } else {
                        // Raw non-FEC block data
                        let block_data = decrypted[4..].to_vec();
                        self.received_blocks[block_idx] = Some(block_data);
                    }
                }

                // Prepare bitmap ACK
                let received_flags: Vec<bool> =
                    self.received_blocks.iter().map(|b| b.is_some()).collect();
                let bitmap_bytes = serialize_ack_bitmap(&received_flags);

                self.tx_frame_sequence += 1;
                let resp_header = Header {
                    version_major: 1,
                    version_minor: 0,
                    frame_type_raw: 0x22, // Ack
                    flags: otx_protocol::flags::ENCRYPTED,
                    session_id: sid,
                    stream_id: self.stream_id,
                    sequence: self.tx_frame_sequence,
                    ack_sequence: frame.header.sequence,
                    payload_len: (bitmap_bytes.len() + 16) as u16,
                    header_len: FIXED_HEADER_LEN as u16,
                };

                let mut resp_header_buf = [0u8; 48];
                resp_header.serialize(&mut resp_header_buf);

                let ciphertext = encrypt_frame_payload(
                    &derived.key_b_to_a,
                    tx_prefix,
                    self.tx_frame_sequence,
                    &resp_header_buf,
                    &bitmap_bytes,
                )?;

                Ok(Some(Frame {
                    header: resp_header,
                    payload: ciphertext,
                }))
            }
            otx_protocol::FrameType::Fin => {
                let manifest = self
                    .manifest
                    .as_ref()
                    .ok_or(SessionError::InvalidTransition)?;

                // 1. Verify if all blocks are received
                let mut file_bytes = Vec::new();
                for opt in &self.received_blocks {
                    let data = opt.as_ref().ok_or(SessionError::NegotiationFailed)?;
                    file_bytes.extend_from_slice(data);
                }

                // Decompress securely if Zstd was used
                let uncompressed_bytes = if manifest.compression_id == 1 {
                    decompress_data_secure(&file_bytes, manifest.file_size)?
                } else {
                    file_bytes
                };

                // 2. Hash Verification (against raw uncompressed data hash)
                let computed_hash = sha256_hash(&uncompressed_bytes);
                if computed_hash != decrypted[..] {
                    self.finished = false;
                    return Err(SessionError::NegotiationFailed);
                }

                // 3. ATOMIC WRITE & COMMIT: Write to temp file, then rename
                let temp_path = self
                    .temp_file_path
                    .as_ref()
                    .ok_or(SessionError::InvalidTransition)?;
                let final_path = self
                    .final_file_path
                    .as_ref()
                    .ok_or(SessionError::InvalidTransition)?;

                {
                    let mut tmp_file =
                        File::create(temp_path).map_err(|_| SessionError::InvalidTransition)?;
                    tmp_file
                        .write_all(&uncompressed_bytes)
                        .map_err(|_| SessionError::InvalidTransition)?;
                }

                fs::rename(temp_path, final_path).map_err(|_| SessionError::InvalidTransition)?;
                self.finished = true;

                // Respond with FIN_ACK
                self.tx_frame_sequence += 1;
                let resp_header = Header {
                    version_major: 1,
                    version_minor: 0,
                    frame_type_raw: 0x31, // FinAck
                    flags: otx_protocol::flags::ENCRYPTED | otx_protocol::flags::FINAL,
                    session_id: sid,
                    stream_id: self.stream_id,
                    sequence: self.tx_frame_sequence,
                    ack_sequence: frame.header.sequence,
                    payload_len: 16,
                    header_len: FIXED_HEADER_LEN as u16,
                };

                let mut resp_header_buf = [0u8; 48];
                resp_header.serialize(&mut resp_header_buf);

                let ciphertext = encrypt_frame_payload(
                    &derived.key_b_to_a,
                    tx_prefix,
                    self.tx_frame_sequence,
                    &resp_header_buf,
                    &[],
                )?;

                Ok(Some(Frame {
                    header: resp_header,
                    payload: ciphertext,
                }))
            }
            _ => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SessionState;
    use otx_protocol::HelloPayload;
    use otx_testkit::{ChannelFaults, VirtualChannel};
    use rand::SeedableRng;
    use rand_chacha::ChaCha8Rng;

    fn make_established_sessions() -> (SessionManager, SessionManager) {
        let mut rng = ChaCha8Rng::seed_from_u64(111);
        let (sec_a, pub_a) = otx_crypto::generate_ephemeral_keypair(&mut rng);
        let (sec_b, pub_b) = otx_crypto::generate_ephemeral_keypair(&mut rng);

        let dummy_h_a = HelloPayload {
            endpoint_nonce: [1; 16],
            ephemeral_public_key: pub_a.to_bytes(),
            supported_versions: vec![(1, 0)],
            supported_codecs: vec![100],
            supported_compressions: vec![0],
            supported_fecs: vec![0],
            max_frame_bytes: 512,
            device_label: None,
            instance_nonce: [10; 16],
            feature_flags: 0,
        };
        let dummy_h_b = HelloPayload {
            endpoint_nonce: [2; 16],
            ephemeral_public_key: pub_b.to_bytes(),
            supported_versions: vec![(1, 0)],
            supported_codecs: vec![100],
            supported_compressions: vec![0],
            supported_fecs: vec![0],
            max_frame_bytes: 512,
            device_label: None,
            instance_nonce: [20; 16],
            feature_flags: 0,
        };

        let mut mgr_a = SessionManager::new(dummy_h_a, sec_a);
        let mut mgr_b = SessionManager::new(dummy_h_b, sec_b);

        // Perform instantaneous handshake to set established session keys
        let f1 = mgr_a.make_local_hello_frame();
        let r1 = mgr_b.handle_rx_frame(&f1).unwrap().unwrap();
        let f2 = mgr_b.make_local_hello_frame();
        let r2 = mgr_a.handle_rx_frame(&f2).unwrap().unwrap();
        let kc_a = mgr_a.handle_rx_frame(&r1).unwrap().unwrap();
        let kc_b = mgr_b.handle_rx_frame(&r2).unwrap().unwrap();
        mgr_a.handle_rx_frame(&kc_b).unwrap();
        mgr_b.handle_rx_frame(&kc_a).unwrap();

        assert_eq!(mgr_a.state, SessionState::Established);
        assert_eq!(mgr_b.state, SessionState::Established);

        (mgr_a, mgr_b)
    }

    #[test]
    fn test_reliable_file_transfer_under_lossy_channel() {
        let (session_a, session_b) = make_established_sessions();

        let temp_dir = std::env::temp_dir().join("otx_test_transfer");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        // 10 KB file data
        let mut original_data = vec![0u8; 10240];
        for i in 0..original_data.len() {
            original_data[i] = (i % 256) as u8;
        }

        let mut sender = FileSender::new(
            "test_doc.txt".to_string(),
            original_data.clone(),
            77,
            1024,
            1,
            0,
        )
        .unwrap();
        let mut receiver = FileReceiver::new(77, temp_dir.clone());

        // 10% packet drop fault on both directions
        let faults = ChannelFaults {
            drop_probability: 0.1,
            duplicate_probability: 0.0,
            corrupt_probability: 0.0,
            reorder_window: 0,
            delay_min_ms: 0,
            delay_max_ms: 0,
        };

        let mut ch_a_to_b = VirtualChannel::new(faults, 9999);
        let mut ch_b_to_a = VirtualChannel::new(faults, 8888);

        let mut time_ms = 0;
        while (!sender.fin_acked || !receiver.finished) && time_ms < 20000 {
            // Send pending frames every 50ms
            if time_ms % 50 == 0 {
                if let Ok(outgoing) = sender.build_outgoing_frames(&session_a, 4) {
                    for frame in outgoing {
                        ch_a_to_b.send(frame.serialize().unwrap());
                    }
                }
            }

            ch_a_to_b.tick(10);
            ch_b_to_a.tick(10);
            time_ms += 10;

            // Deliver data from A to B
            for data in ch_a_to_b.receive() {
                if let Ok(frame) = Frame::deserialize(&data) {
                    if let Ok(Some(feedback)) = receiver.handle_incoming_frame(&session_b, &frame) {
                        ch_b_to_a.send(feedback.serialize().unwrap());
                    }
                }
            }

            // Deliver feedback from B to A
            for feedback_data in ch_b_to_a.receive() {
                if let Ok(frame) = Frame::deserialize(&feedback_data) {
                    let _ = sender.handle_incoming_feedback(&session_a, &frame);
                }
            }
        }

        assert!(receiver.finished);
        assert!(sender.fin_acked);

        let saved_file = temp_dir.join("test_doc.txt");
        assert!(saved_file.exists());
        let saved_data = fs::read(&saved_file).unwrap();
        assert_eq!(saved_data, original_data);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_reliable_file_transfer_under_lossy_channel_with_fec() {
        let (session_a, session_b) = make_established_sessions();

        let temp_dir = std::env::temp_dir().join("otx_test_transfer_fec");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        // 5 KB file data
        let mut original_data = vec![0u8; 5120];
        for i in 0..original_data.len() {
            original_data[i] = (i % 256) as u8;
        }

        // block_size = 1024, fec_id = 1 (RaptorQ FEC enabled)
        let mut sender = FileSender::new(
            "test_fec.txt".to_string(),
            original_data.clone(),
            88,
            1024,
            0,
            1,
        )
        .unwrap();
        let mut receiver = FileReceiver::new(88, temp_dir.clone());

        // 10% packet drop fault
        let faults = ChannelFaults {
            drop_probability: 0.1,
            duplicate_probability: 0.0,
            corrupt_probability: 0.0,
            reorder_window: 0,
            delay_min_ms: 0,
            delay_max_ms: 0,
        };

        let mut ch_a_to_b = VirtualChannel::new(faults, 9999);
        let mut ch_b_to_a = VirtualChannel::new(faults, 8888);

        let mut time_ms = 0;
        while (!sender.fin_acked || !receiver.finished) && time_ms < 20000 {
            if time_ms % 50 == 0 {
                if let Ok(outgoing) = sender.build_outgoing_frames(&session_a, 4) {
                    for frame in outgoing {
                        ch_a_to_b.send(frame.serialize().unwrap());
                    }
                }
            }

            ch_a_to_b.tick(10);
            ch_b_to_a.tick(10);
            time_ms += 10;

            for data in ch_a_to_b.receive() {
                if let Ok(frame) = Frame::deserialize(&data) {
                    if let Ok(Some(feedback)) = receiver.handle_incoming_frame(&session_b, &frame) {
                        ch_b_to_a.send(feedback.serialize().unwrap());
                    }
                }
            }

            for feedback_data in ch_b_to_a.receive() {
                if let Ok(frame) = Frame::deserialize(&feedback_data) {
                    let _ = sender.handle_incoming_feedback(&session_a, &frame);
                }
            }
        }

        assert!(receiver.finished);
        assert!(sender.fin_acked);

        let saved_file = temp_dir.join("test_fec.txt");
        assert!(saved_file.exists());
        let saved_data = fs::read(&saved_file).unwrap();
        assert_eq!(saved_data, original_data);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_path_guard_directory_traversal() {
        let (session_a, session_b) = make_established_sessions();
        let temp_dir = std::env::temp_dir().join("otx_test_pathguard");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let mut sender = FileSender::new(
            "../../../evil_secret.txt".to_string(),
            b"compromised".to_vec(),
            99,
            1024,
            0,
            0,
        )
        .unwrap();
        let mut receiver = FileReceiver::new(99, temp_dir.clone());

        let frames = sender.build_outgoing_frames(&session_a, 1).unwrap();
        let resp = receiver
            .handle_incoming_frame(&session_b, &frames[0])
            .unwrap()
            .unwrap();
        sender.handle_incoming_feedback(&session_a, &resp).unwrap();

        let safe_path = receiver.final_file_path.as_ref().unwrap();
        assert_eq!(safe_path.file_name().unwrap(), "evil_secret.txt");
        assert!(safe_path.starts_with(&temp_dir));

        let _ = fs::remove_dir_all(&temp_dir);
    }
}

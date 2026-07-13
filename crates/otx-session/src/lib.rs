#![forbid(unsafe_code)]

//! OTX session state ownership, cryptographic handshake, and capability negotiation.

pub mod resume;
pub mod transfer;

use otx_crypto::{
    DerivedKeys, StaticSecret, calculate_sas, compute_shared_secret, decrypt_frame_payload,
    derive_keys, encrypt_frame_payload,
};
use otx_protocol::{
    FIXED_HEADER_LEN, Frame, FrameType, Header, HelloAckPayload, HelloPayload, KeyConfirmPayload,
    SessionId,
};
use sha2::{Digest, Sha256};

/// High-level session lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Idle,
    Discovering,
    AwaitingVerification,
    Established,
    Suspended,
    Closing,
    Closed,
    Failed,
}

/// Errors returned by the Session Manager.
#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum SessionError {
    #[error("Endpoint nonces collide")]
    NonceCollision,
    #[error("Capability negotiation failed")]
    NegotiationFailed,
    #[error("Invalid session state transition")]
    InvalidTransition,
    #[error("Cryptography error")]
    CryptoError(#[from] otx_crypto::CryptoError),
    #[error("Protocol logic error: {0}")]
    Protocol(#[from] otx_protocol::ProtocolError),
}

/// Lexicographically elected role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    A, // Smaller tuple (Client/Sender)
    B, // Larger tuple (Server/Receiver)
}

/// The results of a successful capabilities negotiation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NegotiatedCapabilities {
    pub version_major: u8,
    pub version_minor: u8,
    pub codec_profile: u32,
    pub compression_id: u32,
    pub fec_id: u32,
    pub max_frame_bytes: u64,
}

/// A session manager state machine that orchestrates duplex handshake, Diffie-Hellman exchange,
/// operational keys derivation, and secure KEY_CONFIRM frame verification.
pub struct SessionManager {
    pub state: SessionState,
    pub local_hello: HelloPayload,
    pub peer_hello: Option<HelloPayload>,
    pub role: Option<Role>,
    pub session_id: Option<SessionId>,
    pub capabilities: Option<NegotiatedCapabilities>,
    pub ephemeral_secret: StaticSecret,
    pub derived_keys: Option<DerivedKeys>,
    pub sas_value: Option<u32>,
    pub transcript_hash: Option<[u8; 32]>,
    pub key_confirm_sent: bool,
    pub key_confirm_received: bool,
    local_hello_bytes: Vec<u8>,
    peer_hello_bytes: Option<Vec<u8>>,
}

fn sha256_hash(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let out = hasher.finalize();
    let mut res = [0u8; 32];
    res.copy_from_slice(&out);
    res
}

impl SessionManager {
    /// Creates a new SessionManager initialized with a local HELLO payload and an ephemeral private key.
    pub fn new(local_hello: HelloPayload, ephemeral_secret: StaticSecret) -> Self {
        let local_hello_bytes = local_hello.serialize().unwrap_or_default();
        Self {
            state: SessionState::Discovering,
            local_hello,
            peer_hello: None,
            role: None,
            session_id: None,
            capabilities: None,
            ephemeral_secret,
            derived_keys: None,
            sas_value: None,
            transcript_hash: None,
            key_confirm_sent: false,
            key_confirm_received: false,
            local_hello_bytes,
            peer_hello_bytes: None,
        }
    }

    /// Generates a local HELLO frame to advertise capabilities to the peer.
    pub fn make_local_hello_frame(&self) -> Frame {
        let header = Header {
            version_major: 1,
            version_minor: 0,
            frame_type_raw: 0x01, // Hello
            flags: 0,
            session_id: SessionId([0u8; 16]),
            stream_id: 0,
            sequence: 0,
            ack_sequence: 0,
            payload_len: self.local_hello_bytes.len() as u16,
            header_len: FIXED_HEADER_LEN as u16,
        };
        Frame {
            header,
            payload: self.local_hello_bytes.clone(),
        }
    }

    /// Generates a KEY_CONFIRM frame encrypted with the derived confirm_key.
    pub fn make_key_confirm_frame(&mut self) -> Result<Frame, SessionError> {
        let derived = self
            .derived_keys
            .as_ref()
            .ok_or(SessionError::InvalidTransition)?;
        let transcript_hash = self
            .transcript_hash
            .ok_or(SessionError::InvalidTransition)?;
        let sas = self.sas_value.ok_or(SessionError::InvalidTransition)?;
        let role_val = match self.role.ok_or(SessionError::InvalidTransition)? {
            Role::A => 1u8,
            Role::B => 2u8,
        };

        let confirm_payload = KeyConfirmPayload {
            transcript_hash,
            role: role_val,
            confirmed_sas: sas,
            local_policy_flags: 0,
        };

        let mut plain_bytes = [0u8; 41];
        confirm_payload.serialize(&mut plain_bytes);

        // Header configuration for the encrypted KEY_CONFIRM frame
        let header = Header {
            version_major: 1,
            version_minor: 0,
            frame_type_raw: 0x03, // KeyConfirm
            flags: otx_protocol::flags::ENCRYPTED,
            session_id: self.session_id.ok_or(SessionError::InvalidTransition)?,
            stream_id: 0,
            sequence: 1, // First encrypted frame sequence is 1
            ack_sequence: 0,
            payload_len: (41 + 16) as u16, // plaintext (41) + AEAD tag (16)
            header_len: FIXED_HEADER_LEN as u16,
        };

        let mut header_buf = [0u8; 48];
        header.serialize(&mut header_buf);

        let prefix = match self.role.ok_or(SessionError::InvalidTransition)? {
            Role::A => &derived.nonce_prefix_a_to_b,
            Role::B => &derived.nonce_prefix_b_to_a,
        };

        let ciphertext =
            encrypt_frame_payload(&derived.confirm_key, prefix, 1, &header_buf, &plain_bytes)?;

        self.key_confirm_sent = true;
        Ok(Frame {
            header,
            payload: ciphertext,
        })
    }

    /// Processes an incoming frame and drives the session state transition.
    /// Returns an optional response frame (such as HELLO_ACK or KEY_CONFIRM) to be transmitted back.
    pub fn handle_rx_frame(&mut self, frame: &Frame) -> Result<Option<Frame>, SessionError> {
        let frame_type = frame
            .header
            .frame_type()
            .map_err(|_| SessionError::Protocol(otx_protocol::ProtocolError::UnsupportedFrame))?;

        match frame_type {
            FrameType::Hello => {
                if self.peer_hello.is_some() {
                    return Ok(None);
                }

                let peer_hello = HelloPayload::deserialize(&frame.payload)?;

                // Role Election: compare tuples (endpoint_nonce, ephemeral_public_key, instance_nonce)
                let local_tuple = (
                    self.local_hello.endpoint_nonce,
                    self.local_hello.ephemeral_public_key,
                    self.local_hello.instance_nonce,
                );
                let peer_tuple = (
                    peer_hello.endpoint_nonce,
                    peer_hello.ephemeral_public_key,
                    peer_hello.instance_nonce,
                );

                if local_tuple == peer_tuple {
                    self.state = SessionState::Failed;
                    return Err(SessionError::NonceCollision);
                }

                let role = if local_tuple < peer_tuple {
                    Role::A
                } else {
                    Role::B
                };
                self.role = Some(role);

                // Cache serialized bytes
                let peer_hello_bytes = frame.payload.clone();
                self.peer_hello_bytes = Some(peer_hello_bytes.clone());

                // Calculate Session ID: SHA-256("OTX/1 session" || H_A || H_B)[0..16]
                let mut hasher = Sha256::new();
                hasher.update(b"OTX/1 session");
                if role == Role::A {
                    hasher.update(&self.local_hello_bytes);
                    hasher.update(&peer_hello_bytes);
                } else {
                    hasher.update(&peer_hello_bytes);
                    hasher.update(&self.local_hello_bytes);
                }
                let sid_hash = hasher.finalize();
                let mut sid_bytes = [0u8; 16];
                sid_bytes.copy_from_slice(&sid_hash[0..16]);
                let session_id = SessionId(sid_bytes);
                self.session_id = Some(session_id);

                // Capability Negotiation
                let mut negotiated_version = None;
                for &v_local in &self.local_hello.supported_versions {
                    if peer_hello.supported_versions.contains(&v_local) {
                        negotiated_version = Some(v_local);
                        break;
                    }
                }
                let (version_major, version_minor) =
                    negotiated_version.ok_or(SessionError::NegotiationFailed)?;

                let mut negotiated_codec = None;
                for &c_local in &self.local_hello.supported_codecs {
                    if peer_hello.supported_codecs.contains(&c_local) {
                        negotiated_codec = Some(c_local);
                        break;
                    }
                }
                let codec_profile = negotiated_codec.ok_or(SessionError::NegotiationFailed)?;

                let mut negotiated_comp = None;
                for &comp_local in &self.local_hello.supported_compressions {
                    if peer_hello.supported_compressions.contains(&comp_local) {
                        negotiated_comp = Some(comp_local);
                        break;
                    }
                }
                let compression_id = negotiated_comp.ok_or(SessionError::NegotiationFailed)?;

                let mut negotiated_fec = None;
                for &fec_local in &self.local_hello.supported_fecs {
                    if peer_hello.supported_fecs.contains(&fec_local) {
                        negotiated_fec = Some(fec_local);
                        break;
                    }
                }
                let fec_id = negotiated_fec.ok_or(SessionError::NegotiationFailed)?;

                let max_frame_bytes =
                    std::cmp::min(self.local_hello.max_frame_bytes, peer_hello.max_frame_bytes);
                if max_frame_bytes < 64 || max_frame_bytes > 4096 {
                    return Err(SessionError::NegotiationFailed);
                }

                self.capabilities = Some(NegotiatedCapabilities {
                    version_major,
                    version_minor,
                    codec_profile,
                    compression_id,
                    fec_id,
                    max_frame_bytes,
                });

                // Transcript Hash Calculation: SHA-256("OTX/1 transcript" || H_A || H_B || caps_bytes)
                let mut caps_bytes = [0u8; 8];
                caps_bytes[0..2].copy_from_slice(&(codec_profile as u16).to_be_bytes());
                caps_bytes[2..4].copy_from_slice(&(compression_id as u16).to_be_bytes());
                caps_bytes[4..6].copy_from_slice(&(fec_id as u16).to_be_bytes());
                caps_bytes[6..8].copy_from_slice(&(max_frame_bytes as u16).to_be_bytes());

                let mut transcript_hasher = Sha256::new();
                transcript_hasher.update(b"OTX/1 transcript");
                if role == Role::A {
                    transcript_hasher.update(&self.local_hello_bytes);
                    transcript_hasher.update(&peer_hello_bytes);
                } else {
                    transcript_hasher.update(&peer_hello_bytes);
                    transcript_hasher.update(&self.local_hello_bytes);
                }
                transcript_hasher.update(&caps_bytes);
                let th_hash = transcript_hasher.finalize();
                let mut th_bytes = [0u8; 32];
                th_bytes.copy_from_slice(&th_hash);
                self.transcript_hash = Some(th_bytes);

                // Diffie-Hellman secret computation and Operational Keys scheduling
                let shared = compute_shared_secret(
                    &self.ephemeral_secret,
                    &peer_hello.ephemeral_public_key,
                )?;
                let derived = derive_keys(&shared, &th_bytes);
                let sas = calculate_sas(&derived.confirm_key, &th_bytes);

                self.derived_keys = Some(derived);
                self.sas_value = Some(sas);
                self.peer_hello = Some(peer_hello);
                self.state = SessionState::AwaitingVerification;

                // Build HELLO_ACK response
                let peer_hash = sha256_hash(&peer_hello_bytes);
                let local_hash = sha256_hash(&self.local_hello_bytes);

                let ack_payload = HelloAckPayload {
                    peer_hello_hash: peer_hash,
                    local_hello_hash: local_hash,
                    session_id,
                    negotiated_version_major: version_major,
                    negotiated_version_minor: version_minor,
                    negotiated_codec: codec_profile,
                    negotiated_compression: compression_id,
                    negotiated_fec: fec_id,
                    negotiated_max_frame_bytes: max_frame_bytes,
                    feature_flags: 0,
                    instance_nonce: self.local_hello.instance_nonce,
                };

                let payload_bytes = ack_payload.serialize()?;
                let header = Header {
                    version_major: 1,
                    version_minor: 0,
                    frame_type_raw: 0x02, // HelloAck
                    flags: 0,
                    session_id,
                    stream_id: 0,
                    sequence: 0,
                    ack_sequence: 0,
                    payload_len: payload_bytes.len() as u16,
                    header_len: FIXED_HEADER_LEN as u16,
                };

                Ok(Some(Frame {
                    header,
                    payload: payload_bytes,
                }))
            }
            FrameType::HelloAck => {
                if self.state == SessionState::Established || self.key_confirm_sent {
                    let key_confirm_frame = self.make_key_confirm_frame()?;
                    return Ok(Some(key_confirm_frame));
                }

                if self.state != SessionState::AwaitingVerification {
                    return Ok(None);
                }

                let ack = HelloAckPayload::deserialize(&frame.payload)?;

                // Verify HELLO_ACK fields
                let expected_local_hash = sha256_hash(&self.local_hello_bytes);
                let expected_peer_hash = sha256_hash(
                    self.peer_hello_bytes
                        .as_ref()
                        .ok_or(SessionError::InvalidTransition)?,
                );

                if ack.peer_hello_hash != expected_local_hash {
                    self.state = SessionState::Failed;
                    return Err(SessionError::NegotiationFailed);
                }
                if ack.local_hello_hash != expected_peer_hash {
                    self.state = SessionState::Failed;
                    return Err(SessionError::NegotiationFailed);
                }
                if Some(ack.session_id) != self.session_id {
                    self.state = SessionState::Failed;
                    return Err(SessionError::NegotiationFailed);
                }

                // Node B has calculated role, now generates and replies with KEY_CONFIRM
                let key_confirm_frame = self.make_key_confirm_frame()?;
                Ok(Some(key_confirm_frame))
            }
            FrameType::KeyConfirm => {
                if self.state == SessionState::Established {
                    let key_confirm_frame = self.make_key_confirm_frame()?;
                    return Ok(Some(key_confirm_frame));
                }

                if self.state != SessionState::AwaitingVerification {
                    return Ok(None);
                }

                let derived = self
                    .derived_keys
                    .as_ref()
                    .ok_or(SessionError::InvalidTransition)?;
                let prefix = match self.role.ok_or(SessionError::InvalidTransition)? {
                    Role::A => &derived.nonce_prefix_b_to_a, // Peer's transmission prefix
                    Role::B => &derived.nonce_prefix_a_to_b,
                };

                // Decrypt secure KEY_CONFIRM frame payload
                let mut header_buf = [0u8; 48];
                frame.header.serialize(&mut header_buf);

                let decrypted = decrypt_frame_payload(
                    &derived.confirm_key,
                    prefix,
                    frame.header.sequence,
                    &header_buf,
                    &frame.payload,
                )?;

                if decrypted.len() != 41 {
                    self.state = SessionState::Failed;
                    return Err(SessionError::NegotiationFailed);
                }

                let mut plain_bytes = [0u8; 41];
                plain_bytes.copy_from_slice(&decrypted);
                let peer_confirm = KeyConfirmPayload::deserialize(&plain_bytes);

                // Verify transcript hash and SAS match
                if Some(peer_confirm.transcript_hash) != self.transcript_hash {
                    self.state = SessionState::Failed;
                    return Err(SessionError::NegotiationFailed);
                }
                if Some(peer_confirm.confirmed_sas) != self.sas_value {
                    self.state = SessionState::Failed;
                    return Err(SessionError::NegotiationFailed);
                }

                self.key_confirm_received = true;

                // If we haven't sent our own KEY_CONFIRM yet, send it now
                let mut response = None;
                if !self.key_confirm_sent {
                    response = Some(self.make_key_confirm_frame()?);
                }

                // If both key confirms are confirmed, session enters ESTABLISHED
                if self.key_confirm_sent && self.key_confirm_received {
                    self.state = SessionState::Established;
                }

                Ok(response)
            }
            _ => {
                if self.state != SessionState::Established {
                    return Err(SessionError::InvalidTransition);
                }
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand_chacha::ChaCha8Rng;

    fn dummy_hello(endpoint: u8, instance: u8, pub_key: [u8; 32]) -> HelloPayload {
        HelloPayload {
            endpoint_nonce: [endpoint; 16],
            ephemeral_public_key: pub_key,
            supported_versions: vec![(1, 0)],
            supported_codecs: vec![100],
            supported_compressions: vec![0],
            supported_fecs: vec![0],
            max_frame_bytes: 512,
            device_label: None,
            instance_nonce: [instance; 16],
            feature_flags: 0,
        }
    }

    #[test]
    fn test_handshake_establishment_loop() {
        let mut rng = ChaCha8Rng::seed_from_u64(42);
        let (sec_a, pub_a) = otx_crypto::generate_ephemeral_keypair(&mut rng);
        let (sec_b, pub_b) = otx_crypto::generate_ephemeral_keypair(&mut rng);

        let node_a_hello = dummy_hello(1, 10, pub_a.to_bytes());
        let node_b_hello = dummy_hello(2, 20, pub_b.to_bytes());

        let mut mgr_a = SessionManager::new(node_a_hello, sec_a);
        let mut mgr_b = SessionManager::new(node_b_hello, sec_b);

        assert_eq!(mgr_a.state, SessionState::Discovering);
        assert_eq!(mgr_b.state, SessionState::Discovering);

        // 1. Node A generates HELLO and sends to Node B
        let hello_a = mgr_a.make_local_hello_frame();
        let response_b = mgr_b.handle_rx_frame(&hello_a).unwrap();
        assert!(response_b.is_some());
        assert_eq!(mgr_b.state, SessionState::AwaitingVerification);
        assert_eq!(mgr_b.role, Some(Role::B));

        // 2. Node B sends HELLO to Node A
        let hello_b = mgr_b.make_local_hello_frame();
        let response_a = mgr_a.handle_rx_frame(&hello_b).unwrap();
        assert!(response_a.is_some());
        assert_eq!(mgr_a.state, SessionState::AwaitingVerification);
        assert_eq!(mgr_a.role, Some(Role::A));

        // A and B must share same session id
        assert_eq!(mgr_a.session_id, mgr_b.session_id);

        // 3. Node A receives HELLO_ACK response from Node B
        let hello_ack_b = response_b.unwrap();
        let key_confirm_a = mgr_a.handle_rx_frame(&hello_ack_b).unwrap();
        assert!(key_confirm_a.is_some());
        assert!(mgr_a.key_confirm_sent);

        // 4. Node B receives HELLO_ACK response from Node A
        let hello_ack_a = response_a.unwrap();
        let key_confirm_b = mgr_b.handle_rx_frame(&hello_ack_a).unwrap();
        assert!(key_confirm_b.is_some());
        assert!(mgr_b.key_confirm_sent);

        // 5. Node A receives KEY_CONFIRM from Node B
        let resp_from_a = mgr_a.handle_rx_frame(&key_confirm_b.unwrap()).unwrap();
        assert!(resp_from_a.is_none());
        assert!(mgr_a.key_confirm_received);
        assert_eq!(mgr_a.state, SessionState::Established);

        // 6. Node B receives KEY_CONFIRM from Node A
        let resp_from_b = mgr_b.handle_rx_frame(&key_confirm_a.unwrap()).unwrap();
        assert!(resp_from_b.is_none());
        assert!(mgr_b.key_confirm_received);
        assert_eq!(mgr_b.state, SessionState::Established);
    }

    #[test]
    fn test_handshake_under_harsh_lossy_channel() {
        use otx_testkit::{ChannelFaults, VirtualChannel};

        let mut rng = ChaCha8Rng::seed_from_u64(100);
        let (sec_a, pub_a) = otx_crypto::generate_ephemeral_keypair(&mut rng);
        let (sec_b, pub_b) = otx_crypto::generate_ephemeral_keypair(&mut rng);

        let node_a_hello = dummy_hello(1, 10, pub_a.to_bytes());
        let node_b_hello = dummy_hello(2, 20, pub_b.to_bytes());

        let mut mgr_a = SessionManager::new(node_a_hello, sec_a);
        let mut mgr_b = SessionManager::new(node_b_hello, sec_b);

        // 10% Drop, 10% Duplicate, 10% Corruption, 15ms Delay
        let faults = ChannelFaults {
            drop_probability: 0.1,
            duplicate_probability: 0.1,
            corrupt_probability: 0.1,
            reorder_window: 10,
            delay_min_ms: 10,
            delay_max_ms: 20,
        };

        let mut ch_a_to_b = VirtualChannel::new(faults, 1234);
        let mut ch_b_to_a = VirtualChannel::new(faults, 5678);

        let mut last_sent_ack_a: Option<Frame> = None;
        let mut last_sent_ack_b: Option<Frame> = None;

        let mut last_sent_conf_a: Option<Frame> = None;
        let mut last_sent_conf_b: Option<Frame> = None;

        let mut time_ms = 0;
        // Run simulation until both established or timeout
        while (mgr_a.state != SessionState::Established || mgr_b.state != SessionState::Established)
            && time_ms < 10000
        {
            // Periodically (every 100ms) retransmit outstanding frames
            if time_ms % 100 == 0 {
                // Node A retransmission
                match mgr_a.state {
                    SessionState::Discovering => {
                        let f = mgr_a.make_local_hello_frame();
                        ch_a_to_b.send(f.serialize().unwrap());
                    }
                    SessionState::AwaitingVerification => {
                        // Resend HELLO in case peer hasn't received it
                        let f = mgr_a.make_local_hello_frame();
                        ch_a_to_b.send(f.serialize().unwrap());

                        // Resend HelloAck if created
                        if let Some(ref ack) = last_sent_ack_a {
                            ch_a_to_b.send(ack.serialize().unwrap());
                        }

                        // Resend KeyConfirm if created
                        if let Some(ref conf) = last_sent_conf_a {
                            ch_a_to_b.send(conf.serialize().unwrap());
                        }
                    }
                    _ => {}
                }

                // Node B retransmission
                match mgr_b.state {
                    SessionState::Discovering => {
                        let f = mgr_b.make_local_hello_frame();
                        ch_b_to_a.send(f.serialize().unwrap());
                    }
                    SessionState::AwaitingVerification => {
                        let f = mgr_b.make_local_hello_frame();
                        ch_b_to_a.send(f.serialize().unwrap());

                        if let Some(ref ack) = last_sent_ack_b {
                            ch_b_to_a.send(ack.serialize().unwrap());
                        }

                        if let Some(ref conf) = last_sent_conf_b {
                            ch_b_to_a.send(conf.serialize().unwrap());
                        }
                    }
                    _ => {}
                }
            }

            // Step clock
            ch_a_to_b.tick(10);
            ch_b_to_a.tick(10);
            time_ms += 10;

            // Deliver A -> B
            for data in ch_a_to_b.receive() {
                if let Ok(frame) = Frame::deserialize(&data) {
                    match mgr_b.handle_rx_frame(&frame) {
                        Ok(Some(resp)) => {
                            if resp.header.frame_type_raw == 0x02 {
                                last_sent_ack_b = Some(resp.clone());
                            } else if resp.header.frame_type_raw == 0x03 {
                                last_sent_conf_b = Some(resp.clone());
                            }
                            ch_b_to_a.send(resp.serialize().unwrap());
                        }
                        Ok(None) => {}
                        Err(_) => {} // Ignore corrupted frames
                    }
                }
            }

            // Deliver B -> A
            for data in ch_b_to_a.receive() {
                if let Ok(frame) = Frame::deserialize(&data) {
                    match mgr_a.handle_rx_frame(&frame) {
                        Ok(Some(resp)) => {
                            if resp.header.frame_type_raw == 0x02 {
                                last_sent_ack_a = Some(resp.clone());
                            } else if resp.header.frame_type_raw == 0x03 {
                                last_sent_conf_a = Some(resp.clone());
                            }
                            ch_a_to_b.send(resp.serialize().unwrap());
                        }
                        Ok(None) => {}
                        Err(_) => {} // Ignore corrupted
                    }
                }
            }
        }

        assert_eq!(mgr_a.state, SessionState::Established);
        assert_eq!(mgr_b.state, SessionState::Established);
        assert!(time_ms < 10000);
    }
}

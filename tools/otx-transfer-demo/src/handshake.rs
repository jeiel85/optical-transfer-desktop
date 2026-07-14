//! Real handshake: `HELLO` exchange, role election, `SecureMaterial` derivation, interactive SAS
//! confirmation, and mutual `KEY_CONFIRM` (`docs/03_PROTOCOL_SPECIFICATION.md` §7).
//!
//! Every cryptographic step here is the real `otx-crypto`/`otx-session` code exercised elsewhere
//! in this workspace's test suite — nothing is mocked. The one deliberate simplification from the
//! full product is skipping `HELLO_ACK`'s codec-profile negotiation (`docs/03` §8): this demo has
//! exactly one hardcoded "profile" (no optical codec at all), so both sides already know the
//! `negotiated_capabilities` bytes without a negotiation round trip.

use std::error::Error;
use std::io::Write as _;

use otx_crypto::EphemeralKeyPair;
use otx_protocol::{
    FrameFlags, FrameLimits, FrameSequence, FrameType, HelloPayload, OutboundFrame, SessionId,
    VersionPair,
};
use otx_session::handshake::{Role, establish_provisional_identity};
use otx_session::secure_handshake::{SecureMaterial, open_peer_key_confirm, seal_key_confirm};

use crate::aad::frame_aad;
use crate::transport::{FrameReader, FrameWriter};

/// Bytes both endpoints derive identically without a wire round trip, standing in for
/// `docs/03` §8's real negotiated-capabilities transcript (this demo has only one profile).
const NEGOTIATED_CAPABILITIES: &[u8] = b"otx-transfer-demo/v1 profile=named-pipe-minimal";

/// Everything downstream phases need after a verified handshake.
pub(crate) struct HandshakeOutcome {
    /// This endpoint's elected role.
    pub local_role: Role,
    /// The session identifier both endpoints derived.
    pub session_id: SessionId,
    /// Transcript-bound key material for sealing/opening every later frame.
    pub material: SecureMaterial,
}

/// Runs the full handshake over `writer`/`reader`, printing the six-digit verification code and
/// blocking on the local user's confirmation before completing.
///
/// # Errors
/// Returns an error if any frame fails to encode/decode/transmit, if role election collides
/// (`ERR_NONCE_COLLISION`), if key agreement or `KEY_CONFIRM` verification fails, or if the local
/// user declines the verification code.
pub(crate) async fn run(
    writer: &mut FrameWriter,
    reader: &mut FrameReader,
    limits: FrameLimits,
    device_label: Option<String>,
) -> Result<HandshakeOutcome, Box<dyn Error>> {
    let local_ephemeral = EphemeralKeyPair::generate();
    let local_hello = build_local_hello(&local_ephemeral, limits, device_label);

    let local_hello_frame = hello_frame(&local_hello)?;
    let (write_result, peer_hello_frame) = tokio::join!(
        writer.write_frame(&local_hello_frame, limits),
        reader.read_frame(limits)
    );
    write_result?;
    let peer_hello_frame = peer_hello_frame?;
    let peer_hello = HelloPayload::decode(&peer_hello_frame.payload)?;

    let identity = establish_provisional_identity(&local_hello, &peer_hello)?;
    println!(
        "Role elected: {:?}; session id {}",
        identity.local_role,
        hex(&identity.session_id.0)
    );

    let material = SecureMaterial::derive(
        identity.local_role,
        &local_ephemeral,
        peer_hello.ephemeral_public_key,
        &local_hello,
        &peer_hello,
        NEGOTIATED_CAPABILITIES,
    )?;

    let sas_text = otx_crypto::format_sas(material.sas());
    println!();
    println!("=================================================");
    println!("  Verification code: {sas_text}");
    println!("  Compare this with the code on the OTHER process.");
    println!("=================================================");
    let confirmed = tokio::task::spawn_blocking(confirm_sas_interactively)
        .await?
        .map_err(|error| -> Box<dyn Error> { error })?;
    if !confirmed {
        return Err("local user rejected the verification code".into());
    }

    let local_aad = frame_aad(identity.session_id, FrameType::KeyConfirm, 1);
    let local_confirm_plaintext =
        seal_key_confirm(&material, identity.local_role, 1, &local_aad, 0)?;
    let local_confirm_frame = OutboundFrame {
        frame_type: FrameType::KeyConfirm,
        flags: FrameFlags::default().with(FrameFlags::ENCRYPTED),
        session_id: identity.session_id,
        stream_id: 0,
        sequence: FrameSequence(1),
        ack_sequence: FrameSequence(0),
        payload: local_confirm_plaintext,
    };

    let (write_result, peer_confirm_frame) = tokio::join!(
        writer.write_frame(&local_confirm_frame, limits),
        reader.read_frame(limits)
    );
    write_result?;
    let peer_confirm_frame = peer_confirm_frame?;

    let peer_aad = frame_aad(identity.session_id, FrameType::KeyConfirm, 1);
    let peer_fields = open_peer_key_confirm(
        &material,
        identity.local_role,
        1,
        &peer_aad,
        &peer_confirm_frame.payload,
    )?;
    println!(
        "Peer KEY_CONFIRM verified (role={}, sas={:06}). Session ESTABLISHED.",
        peer_fields.sender_role, peer_fields.confirmed_sas
    );

    Ok(HandshakeOutcome {
        local_role: identity.local_role,
        session_id: identity.session_id,
        material,
    })
}

fn build_local_hello(
    ephemeral: &EphemeralKeyPair,
    limits: FrameLimits,
    device_label: Option<String>,
) -> HelloPayload {
    let mut endpoint_nonce = [0u8; 16];
    rand::fill(&mut endpoint_nonce);
    let mut instance_nonce = [0u8; 16];
    rand::fill(&mut instance_nonce);

    HelloPayload {
        endpoint_nonce,
        ephemeral_public_key: ephemeral.public_bytes(),
        supported_versions: vec![VersionPair { major: 1, minor: 0 }],
        supported_profiles: vec![1],
        supported_compression: vec![0, 1],
        supported_fec: vec![0, 1],
        max_frame_bytes: u16::try_from(limits.effective_max()).unwrap_or(u16::MAX),
        device_label,
        instance_nonce,
        feature_flags: 0,
        implementation_version: None,
    }
}

fn hello_frame(hello: &HelloPayload) -> Result<OutboundFrame, Box<dyn Error>> {
    Ok(OutboundFrame {
        frame_type: FrameType::Hello,
        flags: FrameFlags::default(),
        session_id: SessionId([0u8; 16]),
        stream_id: 0,
        sequence: FrameSequence(0),
        ack_sequence: FrameSequence(0),
        payload: hello.encode()?,
    })
}

/// Blocks on the local user typing `y`/`yes` after visually comparing the printed verification
/// code with the peer's. Run via [`tokio::task::spawn_blocking`] since `stdin` reads block a
/// whole OS thread.
fn confirm_sas_interactively() -> Result<bool, Box<dyn Error + Send + Sync>> {
    print!("Does this match the other process's code? [y/N]: ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let answer = line.trim().to_ascii_lowercase();
    Ok(answer == "y" || answer == "yes")
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

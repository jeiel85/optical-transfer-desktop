//! Encrypted `RESUME_OFFER`/`RESUME_ACCEPT` framing for the restart-resume handshake
//! (docs/03 §16.2-16.3).
//!
//! Journal reconciliation and capability storage live in `otx-storage`; this module only builds
//! and opens the authenticated frames that carry them once a fresh session has reached
//! `Established` and its SAS has been confirmed.
//!
//! `RESUME_OFFER`/`RESUME_ACCEPT` are ordinary post-handshake control frames, so — unlike
//! `KEY_CONFIRM`, which uses the dedicated `confirm_key` — they are sealed with the same
//! directional traffic keys (`key_a_to_b`/`key_b_to_a`) as any other established frame
//! (docs/03 §4, §7.4).

use otx_crypto::{DerivedKeys, decrypt_frame_payload, encrypt_frame_payload};
use otx_protocol::{
    FIXED_HEADER_LEN, Frame, FrameType, Header, ResumeAcceptPayload, ResumeOfferPayload, SessionId,
};

use crate::{Role, SessionError};

/// Returns the key and nonce prefix this endpoint uses when it is the sender.
const fn local_send_key_and_prefix(derived: &DerivedKeys, role: Role) -> (&[u8; 32], &[u8; 4]) {
    match role {
        Role::A => (&derived.key_a_to_b, &derived.nonce_prefix_a_to_b),
        Role::B => (&derived.key_b_to_a, &derived.nonce_prefix_b_to_a),
    }
}

/// Returns the key and nonce prefix the peer used when it was the sender.
const fn peer_send_key_and_prefix(derived: &DerivedKeys, role: Role) -> (&[u8; 32], &[u8; 4]) {
    match role {
        Role::A => (&derived.key_b_to_a, &derived.nonce_prefix_b_to_a),
        Role::B => (&derived.key_a_to_b, &derived.nonce_prefix_a_to_b),
    }
}

fn build_encrypted_control_frame(
    derived: &DerivedKeys,
    role: Role,
    session_id: SessionId,
    sequence: u32,
    frame_type: FrameType,
    plaintext: &[u8],
) -> Result<Frame, SessionError> {
    let payload_len = u16::try_from(plaintext.len() + 16)
        .map_err(|_| SessionError::Protocol(otx_protocol::ProtocolError::FrameTooLarge))?;
    let header_len = u16::try_from(FIXED_HEADER_LEN)
        .map_err(|_| SessionError::Protocol(otx_protocol::ProtocolError::FrameTooLarge))?;

    let header = Header {
        version_major: 1,
        version_minor: 0,
        frame_type_raw: frame_type as u8,
        flags: otx_protocol::flags::ENCRYPTED,
        session_id,
        stream_id: 0,
        sequence,
        ack_sequence: 0,
        payload_len,
        header_len,
    };

    let mut header_buf = [0u8; 48];
    header.serialize(&mut header_buf);

    let (key, prefix) = local_send_key_and_prefix(derived, role);
    let ciphertext = encrypt_frame_payload(key, prefix, sequence, &header_buf, plaintext)?;

    Ok(Frame {
        header,
        payload: ciphertext,
    })
}

fn open_encrypted_control_frame(
    frame: &Frame,
    derived: &DerivedKeys,
    role: Role,
    expected_type: FrameType,
) -> Result<Vec<u8>, SessionError> {
    let frame_type = frame
        .header
        .frame_type()
        .map_err(|_| SessionError::Protocol(otx_protocol::ProtocolError::UnsupportedFrame))?;
    if frame_type != expected_type {
        return Err(SessionError::InvalidTransition);
    }

    let mut header_buf = [0u8; 48];
    frame.header.serialize(&mut header_buf);

    let (key, prefix) = peer_send_key_and_prefix(derived, role);
    let plaintext = decrypt_frame_payload(
        key,
        prefix,
        frame.header.sequence,
        &header_buf,
        &frame.payload,
    )?;
    Ok(plaintext)
}

/// Encrypts a `RESUME_OFFER` payload (sender side) using this endpoint's directional traffic key.
///
/// # Errors
///
/// Returns [`SessionError::Protocol`] if `payload` fails to serialize or the frame would exceed
/// the wire size limit, and [`SessionError::CryptoError`] if sealing fails.
pub fn encrypt_resume_offer(
    derived: &DerivedKeys,
    role: Role,
    session_id: SessionId,
    sequence: u32,
    payload: &ResumeOfferPayload,
) -> Result<Frame, SessionError> {
    let plaintext = payload.serialize()?;
    build_encrypted_control_frame(
        derived,
        role,
        session_id,
        sequence,
        FrameType::ResumeOffer,
        &plaintext,
    )
}

/// Opens and parses a received `RESUME_OFFER` frame (receiver side).
///
/// # Errors
///
/// Returns [`SessionError::InvalidTransition`] if `frame` is not a `RESUME_OFFER`,
/// [`SessionError::CryptoError`] if authentication fails, and [`SessionError::Protocol`] if the
/// decrypted payload is malformed.
pub fn decrypt_resume_offer(
    frame: &Frame,
    derived: &DerivedKeys,
    role: Role,
) -> Result<ResumeOfferPayload, SessionError> {
    let plaintext = open_encrypted_control_frame(frame, derived, role, FrameType::ResumeOffer)?;
    Ok(ResumeOfferPayload::deserialize(&plaintext)?)
}

/// Encrypts a `RESUME_ACCEPT` payload (receiver side) using this endpoint's directional traffic key.
///
/// # Errors
///
/// Returns [`SessionError::Protocol`] if `payload` fails to serialize or the frame would exceed
/// the wire size limit, and [`SessionError::CryptoError`] if sealing fails.
pub fn encrypt_resume_accept(
    derived: &DerivedKeys,
    role: Role,
    session_id: SessionId,
    sequence: u32,
    payload: &ResumeAcceptPayload,
) -> Result<Frame, SessionError> {
    let plaintext = payload.serialize()?;
    build_encrypted_control_frame(
        derived,
        role,
        session_id,
        sequence,
        FrameType::ResumeAccept,
        &plaintext,
    )
}

/// Opens and parses a received `RESUME_ACCEPT` frame (sender side).
///
/// # Errors
///
/// Returns [`SessionError::InvalidTransition`] if `frame` is not a `RESUME_ACCEPT`,
/// [`SessionError::CryptoError`] if authentication fails, and [`SessionError::Protocol`] if the
/// decrypted payload is malformed.
pub fn decrypt_resume_accept(
    frame: &Frame,
    derived: &DerivedKeys,
    role: Role,
) -> Result<ResumeAcceptPayload, SessionError> {
    let plaintext = open_encrypted_control_frame(frame, derived, role, FrameType::ResumeAccept)?;
    Ok(ResumeAcceptPayload::deserialize(&plaintext)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use otx_protocol::{
        BlockRange, ResumeDecision, ResumeDecisionKind, ResumeOfferEntry, ResumeOperation,
    };

    fn sample_derived_keys() -> DerivedKeys {
        otx_crypto::derive_keys(&[0x42; 32], &[0x24; 32])
    }

    fn sample_offer() -> ResumeOfferPayload {
        ResumeOfferPayload {
            resume_epoch: 1,
            entries: vec![ResumeOfferEntry {
                journal_uuid: [0x11; 16],
                stream_uuid: [0x22; 16],
                manifest_hash: [0x33; 32],
                resume_capability: [0x44; 32],
                source_fingerprint_hash: [0x55; 32],
                current_source_length: 4096,
                completed_block_ranges: vec![BlockRange { start: 0, count: 3 }],
                verified_transformed_bytes: 3072,
                operation: ResumeOperation::ContinueSend,
            }],
            sender_flags: 0,
        }
    }

    fn sample_accept() -> ResumeAcceptPayload {
        ResumeAcceptPayload {
            resume_epoch: 1,
            decisions: vec![ResumeDecision {
                stream_uuid: [0x22; 16],
                decision: ResumeDecisionKind::Accept,
                reconciled_completed_ranges: vec![BlockRange { start: 0, count: 3 }],
                verified_transformed_bytes: 3072,
                error_code: None,
            }],
            receiver_flags: 0,
        }
    }

    #[test]
    fn test_resume_offer_frame_roundtrip_a_to_b() -> Result<(), SessionError> {
        let derived = sample_derived_keys();
        let session_id = SessionId([0x77; 16]);
        let offer = sample_offer();

        // Role A sends; Role B receives with the same session's derived keys.
        let frame = encrypt_resume_offer(&derived, Role::A, session_id, 5, &offer)?;
        let opened = decrypt_resume_offer(&frame, &derived, Role::B)?;
        assert_eq!(opened, offer);
        Ok(())
    }

    #[test]
    fn test_resume_accept_frame_roundtrip_b_to_a() -> Result<(), SessionError> {
        let derived = sample_derived_keys();
        let session_id = SessionId([0x88; 16]);
        let accept = sample_accept();

        // Role B sends; Role A receives.
        let frame = encrypt_resume_accept(&derived, Role::B, session_id, 6, &accept)?;
        let opened = decrypt_resume_accept(&frame, &derived, Role::A)?;
        assert_eq!(opened, accept);
        Ok(())
    }

    #[test]
    fn test_resume_offer_frame_rejects_wrong_frame_type() -> Result<(), SessionError> {
        let derived = sample_derived_keys();
        let session_id = SessionId([0x99; 16]);
        let accept_frame =
            encrypt_resume_accept(&derived, Role::B, session_id, 1, &sample_accept())?;

        let result = decrypt_resume_offer(&accept_frame, &derived, Role::A);
        assert!(matches!(result, Err(SessionError::InvalidTransition)));
        Ok(())
    }

    #[test]
    fn test_resume_offer_frame_tamper_detected() -> Result<(), SessionError> {
        let derived = sample_derived_keys();
        let session_id = SessionId([0xAA; 16]);
        let mut frame = encrypt_resume_offer(&derived, Role::A, session_id, 2, &sample_offer())?;

        let last = frame.payload.len() - 1;
        frame.payload[last] ^= 0xFF;

        let result = decrypt_resume_offer(&frame, &derived, Role::B);
        assert!(matches!(result, Err(SessionError::CryptoError(_))));
        Ok(())
    }
}

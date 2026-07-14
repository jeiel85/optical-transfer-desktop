//! Deterministic AEAD associated data for every encrypted frame this demo sends.
//!
//! `docs/03_PROTOCOL_SPECIFICATION.md` §4 authenticates the *literal* 48-byte wire header
//! alongside each frame's ciphertext. Reproducing that exactly here would mean serializing the
//! header before sealing (its `payload_len` field is knowable in advance, since AEAD ciphertext
//! length is a deterministic function of plaintext length) and then getting `encode_frame` to
//! reuse those exact bytes — solvable, but more machinery than this demo's actual goal needs.
//!
//! Instead, this demo binds the same *logical* fields the real header would carry into the
//! associated data — session identity, frame type, and sequence number — computed identically by
//! both endpoints without needing the literal wire bytes. A tampered or frame-type-swapped
//! ciphertext still fails authentication exactly as it would with the real header as AAD; the
//! difference is scope (this AAD doesn't also bind `flags`/`stream_id`/`ack_sequence`), not
//! security direction. See this crate's `README.md` for the full list of deliberate
//! simplifications from the real product.

use otx_protocol::{FrameType, SessionId};

/// Builds the associated data for one encrypted frame.
#[must_use]
pub(crate) fn frame_aad(session_id: SessionId, frame_type: FrameType, sequence: u32) -> [u8; 48] {
    let mut aad = [0u8; 48];
    if let Some(slice) = aad.get_mut(0..16) {
        slice.copy_from_slice(&session_id.0);
    }
    if let Some(byte) = aad.get_mut(16) {
        *byte = frame_type.to_byte();
    }
    if let Some(slice) = aad.get_mut(17..21) {
        slice.copy_from_slice(&sequence.to_be_bytes());
    }
    aad
}

//! Per-direction ChaCha20-Poly1305 sealing/opening and nonce construction
//! (`docs/03_PROTOCOL_SPECIFICATION.md` §4).

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit};

/// Errors from sealing or opening a frame payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ChannelError {
    /// AEAD authentication failed: the header (associated data), ciphertext, or tag did not
    /// match what was sealed, or the wrong key was used.
    #[error("AEAD authentication failed")]
    AuthenticationFailed,
}

/// Builds the 12-byte OTX/1 nonce: 4-byte direction prefix, then `sequence` zero-extended to a
/// `u64` and encoded big-endian (`docs/03` §4).
#[must_use]
pub fn build_nonce(nonce_prefix: [u8; 4], sequence: u32) -> [u8; 12] {
    let seq_bytes = u64::from(sequence).to_be_bytes();
    let mut nonce = [0u8; 12];
    for (dst, src) in nonce
        .iter_mut()
        .zip(nonce_prefix.iter().chain(seq_bytes.iter()))
    {
        *dst = *src;
    }
    nonce
}

/// Seals `plaintext` under `key`, authenticating `header_aad` (the exact 48-byte OTX/1 header)
/// alongside it (`docs/03` §4). Returns ciphertext with the 16-byte Poly1305 tag appended.
///
/// # Errors
/// Returns [`ChannelError::AuthenticationFailed`] if the underlying AEAD implementation rejects
/// the operation (for example, a plaintext exceeding the algorithm's length limit).
pub fn seal(
    key: &[u8; 32],
    nonce_prefix: [u8; 4],
    sequence: u32,
    header_aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, ChannelError> {
    let cipher = ChaCha20Poly1305::new(key.into());
    let nonce = build_nonce(nonce_prefix, sequence);
    cipher
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: plaintext,
                aad: header_aad,
            },
        )
        .map_err(|_| ChannelError::AuthenticationFailed)
}

/// Opens `ciphertext_and_tag` under `key`, authenticating `header_aad` alongside it. Returns the
/// recovered plaintext only if authentication succeeds.
///
/// # Errors
/// Returns [`ChannelError::AuthenticationFailed`] if the header, ciphertext, or tag was modified,
/// or if the wrong key/nonce was used.
pub fn open(
    key: &[u8; 32],
    nonce_prefix: [u8; 4],
    sequence: u32,
    header_aad: &[u8],
    ciphertext_and_tag: &[u8],
) -> Result<Vec<u8>, ChannelError> {
    let cipher = ChaCha20Poly1305::new(key.into());
    let nonce = build_nonce(nonce_prefix, sequence);
    cipher
        .decrypt(
            (&nonce).into(),
            Payload {
                msg: ciphertext_and_tag,
                aad: header_aad,
            },
        )
        .map_err(|_| ChannelError::AuthenticationFailed)
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    reason = "fixed-width hex literal test fixtures; out-of-range indices would be a test bug, not runtime input"
)]
mod tests {
    use super::{ChannelError, build_nonce, open, seal};

    fn hex_decode(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0))
            .collect()
    }

    fn hex_encode(bytes: &[u8]) -> String {
        use core::fmt::Write as _;
        let mut out = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            let _ = write!(out, "{byte:02x}");
        }
        out
    }

    #[test]
    fn build_nonce_matches_the_committed_key_confirm_vector() {
        let nonce = build_nonce([0x26, 0x6a, 0xc7, 0x7d], 1);
        assert_eq!(hex_encode(&nonce), "266ac77d0000000000000001");
    }

    /// `test-vectors/frame-vector-002-key-confirm.json`: sealing the committed plaintext under
    /// the committed `key_a_to_b`/nonce/header must reproduce the committed ciphertext-and-tag,
    /// and opening it back must recover the original plaintext.
    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn matches_the_committed_key_confirm_vector() {
        let key: [u8; 32] =
            hex_decode("de49c65c935dba08a0d6b8b2e1b015a789e8bf7b6fafbf87ec5c9130d420b47d")
                .try_into()
                .expect("32 bytes");
        let header = hex_decode(
            "4f545831010003014b8f6f7ea3857b06f1eb94159bdfecae0000000000000001000000000039003000000000a331c08c",
        );
        let plaintext = hex_decode(
            "94a7e007c51fa629efdf68bbf20ff668d19c1eb2fe0f5f1f3bf3fb3e9b65a56c000003b86300000000",
        );
        let expected_sealed = hex_decode(
            "94c6a5cda46d6519906d6b9a5142c02e824795e296b1ba50a3078a6817bcaf465e7590e2455a717094b4b99bcb53c106ad477b14c7ff40faff",
        );

        let sealed =
            seal(&key, [0x26, 0x6a, 0xc7, 0x7d], 1, &header, &plaintext).expect("seal succeeds");
        assert_eq!(sealed, expected_sealed);

        let opened =
            open(&key, [0x26, 0x6a, 0xc7, 0x7d], 1, &header, &sealed).expect("open succeeds");
        assert_eq!(opened, plaintext);
    }

    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn wrong_key_is_rejected() {
        let key: [u8; 32] =
            hex_decode("de49c65c935dba08a0d6b8b2e1b015a789e8bf7b6fafbf87ec5c9130d420b47d")
                .try_into()
                .expect("32 bytes");
        let wrong_key = [0u8; 32];
        let header = hex_decode(
            "4f545831010003014b8f6f7ea3857b06f1eb94159bdfecae0000000000000001000000000039003000000000a331c08c",
        );
        let plaintext = b"secret";

        let sealed = seal(&key, [1, 2, 3, 4], 1, &header, plaintext).expect("seal succeeds");
        assert_eq!(
            open(&wrong_key, [1, 2, 3, 4], 1, &header, &sealed),
            Err(ChannelError::AuthenticationFailed)
        );
    }

    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn modified_header_is_rejected() {
        let key = [7u8; 32];
        let mut header = vec![0u8; 48];
        header[10] = 0xAB;
        let plaintext = b"secret";
        let sealed = seal(&key, [1, 2, 3, 4], 1, &header, plaintext).expect("seal succeeds");

        let mut tampered_header = header.clone();
        tampered_header[0] ^= 0x01;
        assert_eq!(
            open(&key, [1, 2, 3, 4], 1, &tampered_header, &sealed),
            Err(ChannelError::AuthenticationFailed)
        );
    }

    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn modified_ciphertext_is_rejected() {
        let key = [7u8; 32];
        let header = vec![0u8; 48];
        let plaintext = b"secret message";
        let mut sealed = seal(&key, [1, 2, 3, 4], 1, &header, plaintext).expect("seal succeeds");
        sealed[0] ^= 0x01;
        assert_eq!(
            open(&key, [1, 2, 3, 4], 1, &header, &sealed),
            Err(ChannelError::AuthenticationFailed)
        );
    }

    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn modified_tag_is_rejected() {
        let key = [7u8; 32];
        let header = vec![0u8; 48];
        let plaintext = b"secret message";
        let mut sealed = seal(&key, [1, 2, 3, 4], 1, &header, plaintext).expect("seal succeeds");
        let last = sealed.len() - 1;
        sealed[last] ^= 0x01;
        assert_eq!(
            open(&key, [1, 2, 3, 4], 1, &header, &sealed),
            Err(ChannelError::AuthenticationFailed)
        );
    }

    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn a_recorded_frame_cannot_be_replayed_with_the_same_sequence_into_a_different_session() {
        // "Replay into a fresh session" means a different session's traffic key: the recorded
        // ciphertext must not open under it even with the same nonce prefix/sequence.
        let original_key = [7u8; 32];
        let fresh_session_key = [8u8; 32];
        let header = vec![0u8; 48];
        let plaintext = b"secret message";
        let sealed =
            seal(&original_key, [1, 2, 3, 4], 1, &header, plaintext).expect("seal succeeds");
        assert_eq!(
            open(&fresh_session_key, [1, 2, 3, 4], 1, &header, &sealed),
            Err(ChannelError::AuthenticationFailed)
        );
    }
}

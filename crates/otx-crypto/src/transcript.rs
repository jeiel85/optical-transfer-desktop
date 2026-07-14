//! Handshake transcript hashing (`docs/03_PROTOCOL_SPECIFICATION.md` §7.4).

use sha2::{Digest, Sha256};

const TRANSCRIPT_DOMAIN: &[u8] = b"OTX/1 transcript";

/// Computes `SHA-256("OTX/1 transcript" || headerless_HELLO_A || headerless_HELLO_B ||
/// negotiated_capabilities)` (`docs/03` §7.4).
///
/// `hello_a`/`hello_b` are the deterministic CBOR HELLO payload bytes (no outer frame header),
/// ordered by elected role — Role A's bytes first. `negotiated_capabilities` is the deterministic
/// CBOR map described in `docs/19_PAYLOAD_SCHEMAS.md` §4.1.
#[must_use]
pub fn transcript_hash(hello_a: &[u8], hello_b: &[u8], negotiated_capabilities: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(TRANSCRIPT_DOMAIN);
    hasher.update(hello_a);
    hasher.update(hello_b);
    hasher.update(negotiated_capabilities);
    hasher.finalize().into()
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    reason = "fixed-width hex literal test fixtures; out-of-range indices would be a test bug, not runtime input"
)]
mod tests {
    use super::transcript_hash;

    fn hex_decode(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0))
            .collect()
    }

    /// `test-vectors/handshake-vector-001.json`: hashing the committed HELLO/negotiated bytes
    /// must reproduce the committed `transcript_hash_hex`.
    #[test]
    fn matches_the_committed_handshake_vector() {
        let hello_a = hex_decode(
            "aa0150000102030405060708090a0b0c0d0e0f02582007a37cbc142093c8b755dc1b10e86cb426374ad16aa853ed0bdfc0b2b86d1c7c038182010004821901011901020582000106820001071902000868566563746f7220410950a0a1a2a3a4a5a6a7a8a9aaabacadaeaf0a00",
        );
        let hello_b = hex_decode(
            "aa0150101112131415161718191a1b1c1d1e1f0258205869aff450549732cbaaed5e5df9b30a6da31cb0e5742bad5ad4a1a768f1a67b038182010004821901011901020582000106820001071902000868566563746f7220420950b0b1b2b3b4b5b6b7b8b9babbbcbdbebf0a00",
        );
        let negotiated = hex_decode("a6018201000219010103010401051902000600");

        let hash = transcript_hash(&hello_a, &hello_b, &negotiated);
        assert_eq!(
            hex_encode(&hash),
            "94a7e007c51fa629efdf68bbf20ff668d19c1eb2fe0f5f1f3bf3fb3e9b65a56c"
        );
    }

    fn hex_encode(bytes: &[u8]) -> String {
        use core::fmt::Write as _;
        let mut out = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            let _ = write!(out, "{byte:02x}");
        }
        out
    }
}

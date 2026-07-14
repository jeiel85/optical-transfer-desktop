//! Short authentication string (SAS) computation (`docs/03_PROTOCOL_SPECIFICATION.md` §7.5).

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

const SAS_DOMAIN: &[u8] = b"OTX/1 SAS";
const SAS_MODULUS: u32 = 1_000_000;

/// Computes the short authentication string integer (`docs/03` §7.5):
/// `BE32(HMAC-SHA-256(confirm_key, "OTX/1 SAS" || transcript_hash)[0..4]) mod 1_000_000`.
///
/// Both endpoints derive the same `confirm_key`/`transcript_hash` and so always compute the same
/// value for a given session.
///
/// # Panics
/// Never panics: HMAC-SHA-256 accepts a key of any length, and `confirm_key` is always exactly
/// 32 bytes.
#[must_use]
pub fn compute_sas(confirm_key: &[u8; 32], transcript_hash: &[u8; 32]) -> u32 {
    #[allow(
        clippy::unwrap_used,
        reason = "HMAC accepts a key of any length; a fixed 32-byte key can never fail"
    )]
    let mut mac = HmacSha256::new_from_slice(confirm_key).unwrap();
    mac.update(SAS_DOMAIN);
    mac.update(transcript_hash);
    let tag = mac.finalize().into_bytes();
    let mut first_four = [0u8; 4];
    for (dst, src) in first_four.iter_mut().zip(tag.iter()) {
        *dst = *src;
    }
    u32::from_be_bytes(first_four) % SAS_MODULUS
}

/// Formats a SAS value as exactly six decimal digits with leading zeros (`docs/03` §7.5:
/// "Display as exactly six decimal digits with leading zeros").
#[must_use]
pub fn format_sas(sas: u32) -> String {
    format!("{:06}", sas % SAS_MODULUS)
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    reason = "fixed-width hex literal test fixtures; out-of-range indices would be a test bug, not runtime input"
)]
mod tests {
    use super::{compute_sas, format_sas};

    fn hex_decode(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0))
            .collect()
    }

    /// `test-vectors/handshake-vector-001.json`: hashing the committed `confirm_key`/
    /// `transcript_hash` must reproduce the committed `sas_decimal`.
    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn matches_the_committed_handshake_vector() {
        let confirm_key: [u8; 32] =
            hex_decode("61a972006b408ccf5caaba64bcc62171c858eef86a366a544417caf589281026")
                .try_into()
                .expect("32 bytes");
        let transcript_hash: [u8; 32] =
            hex_decode("94a7e007c51fa629efdf68bbf20ff668d19c1eb2fe0f5f1f3bf3fb3e9b65a56c")
                .try_into()
                .expect("32 bytes");

        let sas = compute_sas(&confirm_key, &transcript_hash);
        assert_eq!(sas, 243_811);
        assert_eq!(format_sas(sas), "243811");
    }

    #[test]
    fn format_sas_pads_small_values_with_leading_zeros() {
        assert_eq!(format_sas(7), "000007");
        assert_eq!(format_sas(0), "000000");
        assert_eq!(format_sas(999_999), "999999");
    }
}

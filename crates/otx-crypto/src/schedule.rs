//! HKDF-SHA-256 key schedule (`docs/03_PROTOCOL_SPECIFICATION.md` §7.4).

use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroize;

use crate::KeyDirection;

const KEY_SCHEDULE_INFO: &[u8] = b"OTX/1 key schedule";
const KEY_SCHEDULE_LEN: usize = 136;

/// Errors deriving a [`KeySchedule`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KeyScheduleError {
    /// The underlying HKDF implementation rejected the requested output length. Unreachable in
    /// practice: HKDF-SHA-256 bounds this at roughly 8160 bytes, far above the fixed 136 bytes
    /// this schedule requests.
    #[error("HKDF output length is invalid for the configured hash")]
    InvalidLength,
}

/// Per-direction traffic keys, nonce prefixes, the SAS confirmation key, and the resume-binding
/// key, derived by a single HKDF-SHA-256 expansion (`docs/03` §7.4).
///
/// `Debug` never prints key material, and this type does not derive `Clone`/`Serialize`
/// (`docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §6: `SessionCrypto` must not).
pub struct KeySchedule {
    key_a_to_b: [u8; 32],
    key_b_to_a: [u8; 32],
    nonce_prefix_a_to_b: [u8; 4],
    nonce_prefix_b_to_a: [u8; 4],
    confirm_key: [u8; 32],
    resume_binding_key: [u8; 32],
}

impl KeySchedule {
    /// Derives a key schedule from the X25519 shared secret and handshake transcript hash:
    /// `salt = transcript_hash`, `IKM = shared_secret`, `info = "OTX/1 key schedule"`.
    ///
    /// # Errors
    /// See [`KeyScheduleError`].
    pub fn derive(
        shared_secret: &[u8; 32],
        transcript_hash: &[u8; 32],
    ) -> Result<Self, KeyScheduleError> {
        let hkdf = Hkdf::<Sha256>::new(Some(transcript_hash), shared_secret);
        let mut okm = [0u8; KEY_SCHEDULE_LEN];
        hkdf.expand(KEY_SCHEDULE_INFO, &mut okm)
            .map_err(|_| KeyScheduleError::InvalidLength)?;

        let (key_a_to_b, rest) = okm.split_at(32);
        let (key_b_to_a, rest) = rest.split_at(32);
        let (nonce_prefix_a_to_b, rest) = rest.split_at(4);
        let (nonce_prefix_b_to_a, rest) = rest.split_at(4);
        let (confirm_key, resume_binding_key) = rest.split_at(32);

        let schedule = Self {
            key_a_to_b: to_array(key_a_to_b)?,
            key_b_to_a: to_array(key_b_to_a)?,
            nonce_prefix_a_to_b: to_array(nonce_prefix_a_to_b)?,
            nonce_prefix_b_to_a: to_array(nonce_prefix_b_to_a)?,
            confirm_key: to_array(confirm_key)?,
            resume_binding_key: to_array(resume_binding_key)?,
        };
        okm.zeroize();
        Ok(schedule)
    }

    /// The traffic key for encrypting frames sent in `direction`.
    #[must_use]
    pub const fn traffic_key(&self, direction: KeyDirection) -> &[u8; 32] {
        match direction {
            KeyDirection::AtoB => &self.key_a_to_b,
            KeyDirection::BtoA => &self.key_b_to_a,
        }
    }

    /// The 4-byte nonce prefix for frames sent in `direction`.
    #[must_use]
    pub const fn nonce_prefix(&self, direction: KeyDirection) -> [u8; 4] {
        match direction {
            KeyDirection::AtoB => self.nonce_prefix_a_to_b,
            KeyDirection::BtoA => self.nonce_prefix_b_to_a,
        }
    }

    /// The key used to compute the short authentication string (`docs/03` §7.5).
    #[must_use]
    pub const fn confirm_key(&self) -> &[u8; 32] {
        &self.confirm_key
    }

    /// The key used only to derive per-stream restart-resume capabilities (`docs/03` §7.4, §16.1);
    /// never persisted.
    #[must_use]
    pub const fn resume_binding_key(&self) -> &[u8; 32] {
        &self.resume_binding_key
    }
}

fn to_array<const N: usize>(slice: &[u8]) -> Result<[u8; N], KeyScheduleError> {
    <[u8; N]>::try_from(slice).map_err(|_| KeyScheduleError::InvalidLength)
}

impl Drop for KeySchedule {
    fn drop(&mut self) {
        self.key_a_to_b.zeroize();
        self.key_b_to_a.zeroize();
        self.nonce_prefix_a_to_b.zeroize();
        self.nonce_prefix_b_to_a.zeroize();
        self.confirm_key.zeroize();
        self.resume_binding_key.zeroize();
    }
}

impl core::fmt::Debug for KeySchedule {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("KeySchedule")
            .field("key_a_to_b", &"<redacted>")
            .field("key_b_to_a", &"<redacted>")
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    reason = "fixed-width hex literal test fixtures; out-of-range indices would be a test bug, not runtime input"
)]
mod tests {
    use super::KeySchedule;
    use crate::KeyDirection;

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

    /// `test-vectors/handshake-vector-001.json`: deriving from the committed shared secret and
    /// transcript hash must reproduce every committed key-schedule output exactly.
    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn matches_the_committed_handshake_vector() {
        let shared_secret: [u8; 32] =
            hex_decode("a84dc7c3c8f058b1b2dc4cd1e9b5dc0a7987f88b6a9564cde3391fc421159e77")
                .try_into()
                .expect("32 bytes");
        let transcript_hash: [u8; 32] =
            hex_decode("94a7e007c51fa629efdf68bbf20ff668d19c1eb2fe0f5f1f3bf3fb3e9b65a56c")
                .try_into()
                .expect("32 bytes");

        let schedule =
            KeySchedule::derive(&shared_secret, &transcript_hash).expect("valid derivation");

        assert_eq!(
            hex_encode(schedule.traffic_key(KeyDirection::AtoB)),
            "de49c65c935dba08a0d6b8b2e1b015a789e8bf7b6fafbf87ec5c9130d420b47d"
        );
        assert_eq!(
            hex_encode(schedule.traffic_key(KeyDirection::BtoA)),
            "381d05c33035a4e0e5be8b57fc883ab89db6937c655f6d1c3a0a6aae34df4d06"
        );
        assert_eq!(
            hex_encode(&schedule.nonce_prefix(KeyDirection::AtoB)),
            "266ac77d"
        );
        assert_eq!(
            hex_encode(&schedule.nonce_prefix(KeyDirection::BtoA)),
            "9ef13335"
        );
        assert_eq!(
            hex_encode(schedule.confirm_key()),
            "61a972006b408ccf5caaba64bcc62171c858eef86a366a544417caf589281026"
        );
        assert_eq!(
            hex_encode(schedule.resume_binding_key()),
            "a58de957e1517e802efe50ddb1a065407fa75a98c6ff70d1f6649c5536b3aca7"
        );
    }
}

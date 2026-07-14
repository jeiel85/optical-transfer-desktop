//! `KEY_CONFIRM` (`0x03`) plaintext binary layout.
//!
//! `docs/03_PROTOCOL_SPECIFICATION.md` §7.6, `docs/19_PAYLOAD_SCHEMAS.md` §5. Sent
//! AEAD-encrypted under the sender's direction traffic key; this module only encodes/decodes the
//! 41-byte plaintext itself.

const KEY_CONFIRM_LEN: usize = 41;
const SAS_UPPER_BOUND: u32 = 1_000_000;

/// Errors validating or decoding [`KeyConfirmFields`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KeyConfirmError {
    /// The plaintext was not exactly [`KEY_CONFIRM_LEN`] bytes.
    #[error("KEY_CONFIRM plaintext must be exactly {KEY_CONFIRM_LEN} bytes, got {0}")]
    WrongLength(usize),
    /// `confirmed_sas` was not below 1,000,000 (`docs/19` §5: "The SAS integer must be below
    /// 1,000,000").
    #[error("SAS value must be below 1,000,000, got {0}")]
    SasOutOfRange(u32),
    /// `sender_role` was neither 0 (Role A) nor 1 (Role B).
    #[error("sender_role must be 0 or 1, got {0}")]
    InvalidRole(u8),
}

/// The 41-byte `KEY_CONFIRM` plaintext (`docs/03` §7.6): transcript hash, sender role, confirmed
/// SAS, and local policy flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyConfirmFields {
    /// The handshake transcript hash, proving both this frame and its sender computed the same
    /// transcript.
    pub transcript_hash: [u8; 32],
    /// The sender's elected role (0 = Role A, 1 = Role B).
    pub sender_role: u8,
    /// The six-digit SAS value the local user confirmed, as an integer below 1,000,000.
    pub confirmed_sas: u32,
    /// Local policy flags; unknown critical flags abort, unknown advisory flags are ignored
    /// (`docs/19` §5) — that policy lives above this codec.
    pub local_policy_flags: u32,
}

impl KeyConfirmFields {
    /// Validates field bounds.
    ///
    /// # Errors
    /// Returns [`KeyConfirmError::SasOutOfRange`] or [`KeyConfirmError::InvalidRole`].
    pub const fn validate(&self) -> Result<(), KeyConfirmError> {
        if self.confirmed_sas >= SAS_UPPER_BOUND {
            return Err(KeyConfirmError::SasOutOfRange(self.confirmed_sas));
        }
        if self.sender_role > 1 {
            return Err(KeyConfirmError::InvalidRole(self.sender_role));
        }
        Ok(())
    }

    /// Encodes the fixed 41-byte binary plaintext.
    ///
    /// # Errors
    /// Returns an error if [`Self::validate`] fails.
    pub fn encode(&self) -> Result<[u8; KEY_CONFIRM_LEN], KeyConfirmError> {
        self.validate()?;
        let sas_bytes = self.confirmed_sas.to_be_bytes();
        let flags_bytes = self.local_policy_flags.to_be_bytes();
        let role_byte = [self.sender_role];

        let mut out = [0u8; KEY_CONFIRM_LEN];
        let source = self
            .transcript_hash
            .iter()
            .chain(role_byte.iter())
            .chain(sas_bytes.iter())
            .chain(flags_bytes.iter());
        for (dst, src) in out.iter_mut().zip(source) {
            *dst = *src;
        }
        Ok(out)
    }

    /// Decodes and validates a 41-byte `KEY_CONFIRM` plaintext.
    ///
    /// # Errors
    /// Returns [`KeyConfirmError::WrongLength`] if `bytes` is not exactly 41 bytes, or a
    /// validation error from [`Self::validate`].
    pub fn decode(bytes: &[u8]) -> Result<Self, KeyConfirmError> {
        if bytes.len() != KEY_CONFIRM_LEN {
            return Err(KeyConfirmError::WrongLength(bytes.len()));
        }
        let (hash_slice, rest) = bytes.split_at(32);
        let (role_slice, rest) = rest.split_at(1);
        let (sas_slice, flags_slice) = rest.split_at(4);

        let transcript_hash: [u8; 32] = hash_slice
            .try_into()
            .map_err(|_| KeyConfirmError::WrongLength(bytes.len()))?;
        let sender_role = *role_slice
            .first()
            .ok_or(KeyConfirmError::WrongLength(bytes.len()))?;
        let sas_bytes: [u8; 4] = sas_slice
            .try_into()
            .map_err(|_| KeyConfirmError::WrongLength(bytes.len()))?;
        let flags_bytes: [u8; 4] = flags_slice
            .try_into()
            .map_err(|_| KeyConfirmError::WrongLength(bytes.len()))?;

        let fields = Self {
            transcript_hash,
            sender_role,
            confirmed_sas: u32::from_be_bytes(sas_bytes),
            local_policy_flags: u32::from_be_bytes(flags_bytes),
        };
        fields.validate()?;
        Ok(fields)
    }
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    reason = "fixed-width hex literal test fixtures; out-of-range indices would be a test bug, not runtime input"
)]
mod tests {
    use super::{KeyConfirmError, KeyConfirmFields};

    fn hex_decode(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0))
            .collect()
    }

    /// `test-vectors/frame-vector-002-key-confirm.json`: the committed 41-byte plaintext must
    /// decode to the transcript hash, role, and SAS from `handshake-vector-001.json`, and
    /// re-encoding must reproduce the exact same bytes.
    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn matches_the_committed_key_confirm_vector() {
        let plaintext = hex_decode(
            "94a7e007c51fa629efdf68bbf20ff668d19c1eb2fe0f5f1f3bf3fb3e9b65a56c000003b86300000000",
        );
        let fields = KeyConfirmFields::decode(&plaintext).expect("valid plaintext decodes");

        assert_eq!(
            fields.transcript_hash.to_vec(),
            hex_decode("94a7e007c51fa629efdf68bbf20ff668d19c1eb2fe0f5f1f3bf3fb3e9b65a56c")
        );
        assert_eq!(fields.sender_role, 0);
        assert_eq!(fields.confirmed_sas, 243_811);
        assert_eq!(fields.local_policy_flags, 0);

        assert_eq!(
            fields.encode().expect("valid fields encode").to_vec(),
            plaintext
        );
    }

    #[test]
    fn decode_rejects_wrong_length() {
        assert_eq!(
            KeyConfirmFields::decode(&[0u8; 40]),
            Err(KeyConfirmError::WrongLength(40))
        );
        assert_eq!(
            KeyConfirmFields::decode(&[0u8; 42]),
            Err(KeyConfirmError::WrongLength(42))
        );
    }

    #[test]
    fn encode_rejects_sas_at_or_above_one_million() {
        let fields = KeyConfirmFields {
            transcript_hash: [0u8; 32],
            sender_role: 0,
            confirmed_sas: 1_000_000,
            local_policy_flags: 0,
        };
        assert_eq!(
            fields.encode(),
            Err(KeyConfirmError::SasOutOfRange(1_000_000))
        );
    }

    #[test]
    fn encode_rejects_invalid_role() {
        let fields = KeyConfirmFields {
            transcript_hash: [0u8; 32],
            sender_role: 2,
            confirmed_sas: 0,
            local_policy_flags: 0,
        };
        assert_eq!(fields.encode(), Err(KeyConfirmError::InvalidRole(2)));
    }
}

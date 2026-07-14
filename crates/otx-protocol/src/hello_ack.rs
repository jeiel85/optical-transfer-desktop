//! Deterministic `HELLO_ACK` (`0x02`) payload encoding (`docs/19_PAYLOAD_SCHEMAS.md` §4).

use crate::cbor::{
    CborError, CborReader, write_array_header, write_bytes, write_map_header, write_uint,
};
use crate::hello::VersionPair;

/// Deterministic `HELLO_ACK` payload (`docs/19` §4). All eleven keys are mandatory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelloAckPayload {
    /// Key 1: SHA-256 over the sender's own deterministic HELLO bytes.
    pub local_hello_hash: [u8; 32],
    /// Key 2: SHA-256 over the peer's deterministic HELLO bytes, as the sender received them.
    pub peer_hello_hash: [u8; 32],
    /// Key 3: derived session identifier.
    pub session_id: [u8; 16],
    /// Key 4: the sender's elected role (0 = Role A, 1 = Role B).
    pub sender_role: u8,
    /// Key 5: selected protocol version.
    pub selected_version: VersionPair,
    /// Key 6: selected optical profile ID.
    pub selected_profile_id: u16,
    /// Key 7: selected compression ID.
    pub selected_compression_id: u16,
    /// Key 8: selected FEC ID.
    pub selected_fec_id: u16,
    /// Key 9: selected maximum frame bytes.
    pub selected_max_frame_bytes: u16,
    /// Key 10: negotiated feature flags.
    pub negotiated_feature_flags: u64,
    /// Key 11: acknowledgement nonce.
    pub ack_nonce: [u8; 16],
}

/// Errors validating or decoding a [`HelloAckPayload`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HelloAckError {
    /// Underlying CBOR structural error.
    #[error(transparent)]
    Cbor(#[from] CborError),
    /// A field's value is outside its declared bound.
    #[error("field {field} is outside its declared bounds")]
    FieldOutOfBounds {
        /// Name of the offending field.
        field: &'static str,
    },
    /// A key not in `1..=11` appeared in the map.
    #[error("unknown HELLO_ACK field key {0}")]
    UnknownKey(u64),
    /// A mandatory key was absent.
    #[error("missing mandatory HELLO_ACK field key {0}")]
    MissingKey(u64),
}

impl HelloAckPayload {
    /// Validates field bounds (`docs/19` §4).
    ///
    /// # Errors
    /// Returns [`HelloAckError::FieldOutOfBounds`] naming the first violated field.
    pub const fn validate(&self) -> Result<(), HelloAckError> {
        if self.sender_role > 1 {
            return Err(HelloAckError::FieldOutOfBounds {
                field: "sender_role",
            });
        }
        Ok(())
    }

    /// Encodes this payload as canonical deterministic CBOR.
    ///
    /// # Errors
    /// Returns [`HelloAckError::FieldOutOfBounds`] if a field fails [`Self::validate`].
    pub fn encode(&self) -> Result<Vec<u8>, HelloAckError> {
        self.validate()?;

        let mut out = Vec::new();
        write_map_header(&mut out, 11);

        write_uint(&mut out, 1);
        write_bytes(&mut out, &self.local_hello_hash);
        write_uint(&mut out, 2);
        write_bytes(&mut out, &self.peer_hello_hash);
        write_uint(&mut out, 3);
        write_bytes(&mut out, &self.session_id);
        write_uint(&mut out, 4);
        write_uint(&mut out, u64::from(self.sender_role));
        write_uint(&mut out, 5);
        write_array_header(&mut out, 2);
        write_uint(&mut out, u64::from(self.selected_version.major));
        write_uint(&mut out, u64::from(self.selected_version.minor));
        write_uint(&mut out, 6);
        write_uint(&mut out, u64::from(self.selected_profile_id));
        write_uint(&mut out, 7);
        write_uint(&mut out, u64::from(self.selected_compression_id));
        write_uint(&mut out, 8);
        write_uint(&mut out, u64::from(self.selected_fec_id));
        write_uint(&mut out, 9);
        write_uint(&mut out, u64::from(self.selected_max_frame_bytes));
        write_uint(&mut out, 10);
        write_uint(&mut out, self.negotiated_feature_flags);
        write_uint(&mut out, 11);
        write_bytes(&mut out, &self.ack_nonce);

        Ok(out)
    }

    /// Decodes and validates a canonical `HELLO_ACK` payload.
    ///
    /// # Errors
    /// Returns [`HelloAckError`] for any structural, ordering, or bounds violation.
    pub fn decode(bytes: &[u8]) -> Result<Self, HelloAckError> {
        let mut reader = CborReader::new(bytes);
        let entry_count = reader.read_map_header()?;

        let mut local_hello_hash: Option<[u8; 32]> = None;
        let mut peer_hello_hash: Option<[u8; 32]> = None;
        let mut session_id: Option<[u8; 16]> = None;
        let mut sender_role: Option<u8> = None;
        let mut selected_version: Option<VersionPair> = None;
        let mut selected_profile_id: Option<u16> = None;
        let mut selected_compression_id: Option<u16> = None;
        let mut selected_fec_id: Option<u16> = None;
        let mut selected_max_frame_bytes: Option<u16> = None;
        let mut negotiated_feature_flags: Option<u64> = None;
        let mut ack_nonce: Option<[u8; 16]> = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => local_hello_hash = Some(read_fixed_bytes(&mut reader, "local_hello_hash")?),
                2 => peer_hello_hash = Some(read_fixed_bytes(&mut reader, "peer_hello_hash")?),
                3 => session_id = Some(read_fixed_bytes(&mut reader, "session_id")?),
                4 => {
                    sender_role = Some(u8::try_from(reader.read_uint()?).map_err(|_| {
                        HelloAckError::FieldOutOfBounds {
                            field: "sender_role",
                        }
                    })?);
                }
                5 => {
                    let pair_len = reader.read_array_header()?;
                    if pair_len != 2 {
                        return Err(HelloAckError::FieldOutOfBounds {
                            field: "selected_version",
                        });
                    }
                    let major = u8::try_from(reader.read_uint()?).map_err(|_| {
                        HelloAckError::FieldOutOfBounds {
                            field: "selected_version",
                        }
                    })?;
                    let minor = u8::try_from(reader.read_uint()?).map_err(|_| {
                        HelloAckError::FieldOutOfBounds {
                            field: "selected_version",
                        }
                    })?;
                    selected_version = Some(VersionPair { major, minor });
                }
                6 => selected_profile_id = Some(read_u16(&mut reader, "selected_profile_id")?),
                7 => {
                    selected_compression_id =
                        Some(read_u16(&mut reader, "selected_compression_id")?);
                }
                8 => selected_fec_id = Some(read_u16(&mut reader, "selected_fec_id")?),
                9 => {
                    selected_max_frame_bytes =
                        Some(read_u16(&mut reader, "selected_max_frame_bytes")?);
                }
                10 => negotiated_feature_flags = Some(reader.read_uint()?),
                11 => ack_nonce = Some(read_fixed_bytes(&mut reader, "ack_nonce")?),
                other => return Err(HelloAckError::UnknownKey(other)),
            }
        }
        reader.expect_exhausted()?;

        let payload = Self {
            local_hello_hash: local_hello_hash.ok_or(HelloAckError::MissingKey(1))?,
            peer_hello_hash: peer_hello_hash.ok_or(HelloAckError::MissingKey(2))?,
            session_id: session_id.ok_or(HelloAckError::MissingKey(3))?,
            sender_role: sender_role.ok_or(HelloAckError::MissingKey(4))?,
            selected_version: selected_version.ok_or(HelloAckError::MissingKey(5))?,
            selected_profile_id: selected_profile_id.ok_or(HelloAckError::MissingKey(6))?,
            selected_compression_id: selected_compression_id.ok_or(HelloAckError::MissingKey(7))?,
            selected_fec_id: selected_fec_id.ok_or(HelloAckError::MissingKey(8))?,
            selected_max_frame_bytes: selected_max_frame_bytes
                .ok_or(HelloAckError::MissingKey(9))?,
            negotiated_feature_flags: negotiated_feature_flags
                .ok_or(HelloAckError::MissingKey(10))?,
            ack_nonce: ack_nonce.ok_or(HelloAckError::MissingKey(11))?,
        };
        payload.validate()?;
        Ok(payload)
    }
}

fn read_fixed_bytes<const N: usize>(
    reader: &mut CborReader<'_>,
    field: &'static str,
) -> Result<[u8; N], HelloAckError> {
    let bytes = reader.read_bytes()?;
    <[u8; N]>::try_from(bytes).map_err(|_| HelloAckError::FieldOutOfBounds { field })
}

fn read_u16(reader: &mut CborReader<'_>, field: &'static str) -> Result<u16, HelloAckError> {
    u16::try_from(reader.read_uint()?).map_err(|_| HelloAckError::FieldOutOfBounds { field })
}

#[cfg(test)]
mod tests {
    use super::{HelloAckError, HelloAckPayload};
    use crate::hello::VersionPair;

    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn sample() -> HelloAckPayload {
        HelloAckPayload {
            local_hello_hash: [1u8; 32],
            peer_hello_hash: [2u8; 32],
            session_id: [3u8; 16],
            sender_role: 0,
            selected_version: VersionPair { major: 1, minor: 0 },
            selected_profile_id: 0x0102,
            selected_compression_id: 0,
            selected_fec_id: 0,
            selected_max_frame_bytes: 512,
            negotiated_feature_flags: 0,
            ack_nonce: [4u8; 16],
        }
    }

    #[test]
    #[allow(
        clippy::expect_used,
        reason = "panicking on unexpected test input is correct test-failure behavior"
    )]
    fn encode_then_decode_round_trips() {
        let ack = sample();
        let bytes = ack.encode().expect("valid payload encodes");
        let decoded = HelloAckPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, ack);
    }

    #[test]
    fn rejects_sender_role_above_one() {
        let mut ack = sample();
        ack.sender_role = 2;
        assert!(matches!(
            ack.validate(),
            Err(HelloAckError::FieldOutOfBounds {
                field: "sender_role"
            })
        ));
    }

    #[test]
    fn decode_rejects_missing_mandatory_key() {
        let bytes = vec![0xA0];
        assert!(matches!(
            HelloAckPayload::decode(&bytes),
            Err(HelloAckError::MissingKey(1))
        ));
    }
}

#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    use super::HelloAckPayload;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        /// The HELLO_ACK decoder must never panic on arbitrary bytes.
        #[test]
        fn decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
            let _ = HelloAckPayload::decode(&bytes);
        }
    }
}

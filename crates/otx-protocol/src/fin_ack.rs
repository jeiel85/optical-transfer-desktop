//! Deterministic `FIN_ACK` (`0x31`) payload encoding (`docs/19_PAYLOAD_SCHEMAS.md` §16).

use crate::cbor::{CborError, CborReader, write_bytes, write_map_header, write_uint};

/// Completion status reported by `FIN_ACK` (`docs/19` §2.5 completion-status registry).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionStatus {
    /// The file verified and was atomically committed.
    Committed,
    /// The receiver rejected the stream.
    Rejected,
    /// Commit failed (for example, a digest mismatch or storage error).
    Failed,
}

impl CompletionStatus {
    const fn to_wire(self) -> u8 {
        match self {
            Self::Committed => 0,
            Self::Rejected => 1,
            Self::Failed => 2,
        }
    }

    const fn from_wire(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Committed),
            1 => Some(Self::Rejected),
            2 => Some(Self::Failed),
            _ => None,
        }
    }
}

/// Deterministic `FIN_ACK` payload (`docs/19` §16). The final local path is never transmitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinAckPayload {
    /// Key 1: which stream this confirms.
    pub stream_uuid: [u8; 16],
    /// Key 2: the manifest hash this confirms.
    pub manifest_hash: [u8; 32],
    /// Key 3: the completion outcome.
    pub status: CompletionStatus,
    /// Key 4: the receiver's verified original SHA-256, present only on `Committed`.
    pub verified_original_sha256: Option<[u8; 32]>,
    /// Key 5: total committed logical bytes.
    pub committed_logical_bytes: u64,
    /// Key 6: a stable error code, present only on a non-`Committed` status.
    pub error_code: Option<u32>,
    /// Key 7: receiver's monotonic commit timestamp in milliseconds.
    pub receiver_commit_monotonic_ms: u64,
}

/// Errors validating or decoding a [`FinAckPayload`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FinAckError {
    /// Underlying CBOR structural error.
    #[error(transparent)]
    Cbor(#[from] CborError),
    /// A field's value did not fit its declared width.
    #[error("field {field} is outside its declared bounds")]
    FieldOutOfBounds {
        /// Name of the offending field.
        field: &'static str,
    },
    /// The `status` field held a value outside `docs/19` §2.5's registry.
    #[error("unknown completion status {0}")]
    UnknownStatus(u8),
    /// A key not in `1..=7` appeared in the map.
    #[error("unknown FIN_ACK field key {0}")]
    UnknownKey(u64),
    /// A mandatory key was absent.
    #[error("missing mandatory FIN_ACK field key {0}")]
    MissingKey(u64),
}

impl FinAckPayload {
    /// Encodes this payload as canonical deterministic CBOR.
    ///
    /// # Errors
    /// This payload has no field-specific bounds beyond its wire widths, so encoding never fails
    /// once constructed with in-range Rust integer types.
    pub fn encode(&self) -> Result<Vec<u8>, FinAckError> {
        let mut out = Vec::new();
        let entry_count = 5
            + usize::from(self.verified_original_sha256.is_some())
            + usize::from(self.error_code.is_some());
        write_map_header(&mut out, entry_count);
        write_uint(&mut out, 1);
        write_bytes(&mut out, &self.stream_uuid);
        write_uint(&mut out, 2);
        write_bytes(&mut out, &self.manifest_hash);
        write_uint(&mut out, 3);
        write_uint(&mut out, u64::from(self.status.to_wire()));
        if let Some(digest) = &self.verified_original_sha256 {
            write_uint(&mut out, 4);
            write_bytes(&mut out, digest);
        }
        write_uint(&mut out, 5);
        write_uint(&mut out, self.committed_logical_bytes);
        if let Some(code) = self.error_code {
            write_uint(&mut out, 6);
            write_uint(&mut out, u64::from(code));
        }
        write_uint(&mut out, 7);
        write_uint(&mut out, self.receiver_commit_monotonic_ms);
        Ok(out)
    }

    /// Decodes a canonical `FIN_ACK` payload.
    ///
    /// # Errors
    /// Returns [`FinAckError`] for any structural, ordering, or bounds violation.
    pub fn decode(bytes: &[u8]) -> Result<Self, FinAckError> {
        let mut reader = CborReader::new(bytes);
        let entry_count = reader.read_map_header()?;

        let mut stream_uuid = None;
        let mut manifest_hash = None;
        let mut status = None;
        let mut verified_original_sha256 = None;
        let mut committed_logical_bytes = None;
        let mut error_code = None;
        let mut receiver_commit_monotonic_ms = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => stream_uuid = Some(read_bytes16(&mut reader, "stream_uuid")?),
                2 => manifest_hash = Some(read_bytes32(&mut reader, "manifest_hash")?),
                3 => {
                    let raw = read_u8(&mut reader, "status")?;
                    status = Some(
                        CompletionStatus::from_wire(raw).ok_or(FinAckError::UnknownStatus(raw))?,
                    );
                }
                4 => {
                    verified_original_sha256 =
                        Some(read_bytes32(&mut reader, "verified_original_sha256")?);
                }
                5 => committed_logical_bytes = Some(reader.read_uint()?),
                6 => error_code = Some(read_u32(&mut reader, "error_code")?),
                7 => receiver_commit_monotonic_ms = Some(reader.read_uint()?),
                other => return Err(FinAckError::UnknownKey(other)),
            }
        }
        reader.expect_exhausted()?;

        Ok(Self {
            stream_uuid: stream_uuid.ok_or(FinAckError::MissingKey(1))?,
            manifest_hash: manifest_hash.ok_or(FinAckError::MissingKey(2))?,
            status: status.ok_or(FinAckError::MissingKey(3))?,
            verified_original_sha256,
            committed_logical_bytes: committed_logical_bytes.ok_or(FinAckError::MissingKey(5))?,
            error_code,
            receiver_commit_monotonic_ms: receiver_commit_monotonic_ms
                .ok_or(FinAckError::MissingKey(7))?,
        })
    }
}

fn read_u8(reader: &mut CborReader<'_>, field: &'static str) -> Result<u8, FinAckError> {
    u8::try_from(reader.read_uint()?).map_err(|_| FinAckError::FieldOutOfBounds { field })
}

fn read_u32(reader: &mut CborReader<'_>, field: &'static str) -> Result<u32, FinAckError> {
    u32::try_from(reader.read_uint()?).map_err(|_| FinAckError::FieldOutOfBounds { field })
}

fn read_bytes16(reader: &mut CborReader<'_>, field: &'static str) -> Result<[u8; 16], FinAckError> {
    <[u8; 16]>::try_from(reader.read_bytes()?).map_err(|_| FinAckError::FieldOutOfBounds { field })
}

fn read_bytes32(reader: &mut CborReader<'_>, field: &'static str) -> Result<[u8; 32], FinAckError> {
    <[u8; 32]>::try_from(reader.read_bytes()?).map_err(|_| FinAckError::FieldOutOfBounds { field })
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{CompletionStatus, FinAckError, FinAckPayload};

    fn sample() -> FinAckPayload {
        FinAckPayload {
            stream_uuid: [1u8; 16],
            manifest_hash: [2u8; 32],
            status: CompletionStatus::Committed,
            verified_original_sha256: Some([3u8; 32]),
            committed_logical_bytes: 1000,
            error_code: None,
            receiver_commit_monotonic_ms: 6000,
        }
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let fin_ack = sample();
        let bytes = fin_ack.encode().expect("valid payload encodes");
        let decoded = FinAckPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, fin_ack);
    }

    #[test]
    fn failed_status_with_error_code_round_trips() {
        let fin_ack = FinAckPayload {
            status: CompletionStatus::Failed,
            verified_original_sha256: None,
            error_code: Some(0x0014),
            ..sample()
        };
        let bytes = fin_ack.encode().expect("valid payload encodes");
        let decoded = FinAckPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, fin_ack);
    }

    #[test]
    fn decode_rejects_unknown_status_value() {
        // {1: [16 zero bytes], 2: [32 zero bytes], 3: 9, 5: 0, 7: 0}
        let mut bytes = vec![0xA5, 0x01, 0x50];
        bytes.extend_from_slice(&[0u8; 16]);
        bytes.push(0x02);
        bytes.push(0x58);
        bytes.push(0x20);
        bytes.extend_from_slice(&[0u8; 32]);
        bytes.extend_from_slice(&[0x03, 0x09, 0x05, 0x00, 0x07, 0x00]);
        assert!(matches!(
            FinAckPayload::decode(&bytes),
            Err(FinAckError::UnknownStatus(9))
        ));
    }

    #[test]
    fn decode_rejects_missing_mandatory_key() {
        let bytes = vec![0xA0];
        assert!(matches!(
            FinAckPayload::decode(&bytes),
            Err(FinAckError::MissingKey(1))
        ));
    }
}

#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    use super::FinAckPayload;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        /// The FIN_ACK decoder must never panic on arbitrary bytes.
        #[test]
        fn decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
            let _ = FinAckPayload::decode(&bytes);
        }
    }
}

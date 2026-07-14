//! Deterministic `BATCH_ACCEPT` (`0x11`) payload encoding (`docs/19_PAYLOAD_SCHEMAS.md` §10).

use crate::cbor::{
    CborError, CborReader, write_array_header, write_bytes, write_map_header, write_text,
    write_uint,
};

const MAX_DECISIONS: usize = 1024;
const MAX_RESOLVED_NAME_BYTES: usize = 255;

/// Per-file accept/reject/skip decision (`docs/19` §2.5 offer-decision registry).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferDecision {
    /// Reject this file.
    Reject,
    /// Accept this file.
    Accept,
    /// Skip this file (neither accepted nor rejected as an error).
    Skip,
}

impl OfferDecision {
    const fn to_wire(self) -> u8 {
        match self {
            Self::Reject => 0,
            Self::Accept => 1,
            Self::Skip => 2,
        }
    }

    const fn from_wire(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Reject),
            1 => Some(Self::Accept),
            2 => Some(Self::Skip),
            _ => None,
        }
    }
}

/// Collision-handling policy for an accepted file (`docs/19` §2.5 collision-policy registry).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollisionPolicy {
    /// Save the incoming file under a disambiguated name.
    Rename,
    /// Refuse the incoming file and leave the existing one untouched.
    Reject,
    /// Replace the existing file only after explicit user confirmation.
    ReplaceAfterConfirmation,
}

impl CollisionPolicy {
    const fn to_wire(self) -> u8 {
        match self {
            Self::Rename => 0,
            Self::Reject => 1,
            Self::ReplaceAfterConfirmation => 2,
        }
    }

    const fn from_wire(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Rename),
            1 => Some(Self::Reject),
            2 => Some(Self::ReplaceAfterConfirmation),
            _ => None,
        }
    }
}

/// One file's accept/reject decision within a `BATCH_ACCEPT` (`docs/19` §10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDecision {
    /// Key 1: which offered stream this decides.
    pub stream_uuid: [u8; 16],
    /// Key 2: the decision.
    pub decision: OfferDecision,
    /// Key 3: collision policy, meaningful only when `decision` is `Accept`.
    pub collision_policy: CollisionPolicy,
    /// Key 4: receiver-resolved display name, if the receiver renamed it.
    pub resolved_display_name: Option<String>,
    /// Key 5: rejection reason code, meaningful only when `decision` is `Reject`.
    pub rejection_reason_code: Option<u32>,
}

/// Deterministic `BATCH_ACCEPT` payload (`docs/19` §10). Local destination paths are never
/// transmitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchAcceptPayload {
    /// Key 1: which offered batch this responds to.
    pub batch_uuid: [u8; 16],
    /// Key 2: per-file decisions, max 1024 entries.
    pub decisions: Vec<FileDecision>,
    /// Key 3: advisory receiver free bytes.
    pub receiver_free_bytes: Option<u64>,
    /// Key 4: response flag bits.
    pub response_flags: u32,
}

/// Errors validating or decoding a [`BatchAcceptPayload`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BatchAcceptError {
    /// Underlying CBOR structural error.
    #[error(transparent)]
    Cbor(#[from] CborError),
    /// A field's value is outside its declared bound.
    #[error("field {field} is outside its declared bounds")]
    FieldOutOfBounds {
        /// Name of the offending field.
        field: &'static str,
    },
    /// The `decision`/`collision_policy` field held a value outside its registry.
    #[error("unknown BATCH_ACCEPT enum value {0} for {1}")]
    UnknownEnumValue(u8, &'static str),
    /// A key outside a frame's declared map appeared.
    #[error("unknown BATCH_ACCEPT field key {key} in {context}")]
    UnknownKey {
        /// Which map the unknown key appeared in.
        context: &'static str,
        /// The unknown key.
        key: u64,
    },
    /// A mandatory key was absent.
    #[error("missing mandatory BATCH_ACCEPT field key {key} in {context}")]
    MissingKey {
        /// Which map the mandatory key was missing from.
        context: &'static str,
        /// The missing key.
        key: u64,
    },
}

impl FileDecision {
    const fn validate(&self) -> Result<(), BatchAcceptError> {
        if let Some(name) = &self.resolved_display_name
            && (name.is_empty() || name.len() > MAX_RESOLVED_NAME_BYTES)
        {
            return Err(BatchAcceptError::FieldOutOfBounds {
                field: "decision.resolved_display_name",
            });
        }
        Ok(())
    }

    fn encode(&self, out: &mut Vec<u8>) {
        let entry_count = 3
            + usize::from(self.resolved_display_name.is_some())
            + usize::from(self.rejection_reason_code.is_some());
        write_map_header(out, entry_count);
        write_uint(out, 1);
        write_bytes(out, &self.stream_uuid);
        write_uint(out, 2);
        write_uint(out, u64::from(self.decision.to_wire()));
        write_uint(out, 3);
        write_uint(out, u64::from(self.collision_policy.to_wire()));
        if let Some(name) = &self.resolved_display_name {
            write_uint(out, 4);
            write_text(out, name);
        }
        if let Some(code) = self.rejection_reason_code {
            write_uint(out, 5);
            write_uint(out, u64::from(code));
        }
    }

    fn decode(reader: &mut CborReader<'_>) -> Result<Self, BatchAcceptError> {
        let entry_count = reader.read_map_header()?;
        let mut stream_uuid = None;
        let mut decision = None;
        let mut collision_policy = None;
        let mut resolved_display_name = None;
        let mut rejection_reason_code = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => {
                    let bytes = reader.read_bytes()?;
                    stream_uuid = Some(<[u8; 16]>::try_from(bytes).map_err(|_| {
                        BatchAcceptError::FieldOutOfBounds {
                            field: "decision.stream_uuid",
                        }
                    })?);
                }
                2 => {
                    let raw = read_u8(reader, "decision.decision")?;
                    decision = Some(
                        OfferDecision::from_wire(raw)
                            .ok_or(BatchAcceptError::UnknownEnumValue(raw, "decision"))?,
                    );
                }
                3 => {
                    let raw = read_u8(reader, "decision.collision_policy")?;
                    collision_policy = Some(
                        CollisionPolicy::from_wire(raw)
                            .ok_or(BatchAcceptError::UnknownEnumValue(raw, "collision_policy"))?,
                    );
                }
                4 => resolved_display_name = Some(reader.read_text()?.to_owned()),
                5 => {
                    rejection_reason_code =
                        Some(read_u32(reader, "decision.rejection_reason_code")?);
                }
                other => {
                    return Err(BatchAcceptError::UnknownKey {
                        context: "decision",
                        key: other,
                    });
                }
            }
        }

        let file_decision = Self {
            stream_uuid: stream_uuid.ok_or(BatchAcceptError::MissingKey {
                context: "decision",
                key: 1,
            })?,
            decision: decision.ok_or(BatchAcceptError::MissingKey {
                context: "decision",
                key: 2,
            })?,
            collision_policy: collision_policy.ok_or(BatchAcceptError::MissingKey {
                context: "decision",
                key: 3,
            })?,
            resolved_display_name,
            rejection_reason_code,
        };
        file_decision.validate()?;
        Ok(file_decision)
    }
}

impl BatchAcceptPayload {
    /// Validates field bounds (`docs/19` §10).
    ///
    /// # Errors
    /// Returns [`BatchAcceptError::FieldOutOfBounds`] naming the first violated field.
    pub fn validate(&self) -> Result<(), BatchAcceptError> {
        if self.decisions.len() > MAX_DECISIONS {
            return Err(BatchAcceptError::FieldOutOfBounds { field: "decisions" });
        }
        for decision in &self.decisions {
            decision.validate()?;
        }
        Ok(())
    }

    /// Encodes this payload as canonical deterministic CBOR.
    ///
    /// # Errors
    /// Returns an error if [`Self::validate`] fails.
    pub fn encode(&self) -> Result<Vec<u8>, BatchAcceptError> {
        self.validate()?;
        let mut out = Vec::new();
        let entry_count = 3 + usize::from(self.receiver_free_bytes.is_some());
        write_map_header(&mut out, entry_count);
        write_uint(&mut out, 1);
        write_bytes(&mut out, &self.batch_uuid);
        write_uint(&mut out, 2);
        write_array_header(&mut out, self.decisions.len());
        for decision in &self.decisions {
            decision.encode(&mut out);
        }
        if let Some(free_bytes) = self.receiver_free_bytes {
            write_uint(&mut out, 3);
            write_uint(&mut out, free_bytes);
        }
        write_uint(&mut out, 4);
        write_uint(&mut out, u64::from(self.response_flags));
        Ok(out)
    }

    /// Decodes and validates a canonical `BATCH_ACCEPT` payload.
    ///
    /// # Errors
    /// Returns [`BatchAcceptError`] for any structural, ordering, or bounds violation.
    pub fn decode(bytes: &[u8]) -> Result<Self, BatchAcceptError> {
        let mut reader = CborReader::new(bytes);
        let entry_count = reader.read_map_header()?;

        let mut batch_uuid = None;
        let mut decisions: Option<Vec<FileDecision>> = None;
        let mut receiver_free_bytes = None;
        let mut response_flags = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => {
                    let bytes = reader.read_bytes()?;
                    batch_uuid = Some(<[u8; 16]>::try_from(bytes).map_err(|_| {
                        BatchAcceptError::FieldOutOfBounds {
                            field: "batch_uuid",
                        }
                    })?);
                }
                2 => {
                    let len = reader.read_array_header()?;
                    if len > MAX_DECISIONS {
                        return Err(BatchAcceptError::FieldOutOfBounds { field: "decisions" });
                    }
                    let mut list = Vec::with_capacity(len);
                    for _ in 0..len {
                        list.push(FileDecision::decode(&mut reader)?);
                    }
                    decisions = Some(list);
                }
                3 => receiver_free_bytes = Some(reader.read_uint()?),
                4 => response_flags = Some(read_u32(&mut reader, "response_flags")?),
                other => {
                    return Err(BatchAcceptError::UnknownKey {
                        context: "batch_accept",
                        key: other,
                    });
                }
            }
        }
        reader.expect_exhausted()?;

        let payload = Self {
            batch_uuid: batch_uuid.ok_or(BatchAcceptError::MissingKey {
                context: "batch_accept",
                key: 1,
            })?,
            decisions: decisions.ok_or(BatchAcceptError::MissingKey {
                context: "batch_accept",
                key: 2,
            })?,
            receiver_free_bytes,
            response_flags: response_flags.ok_or(BatchAcceptError::MissingKey {
                context: "batch_accept",
                key: 4,
            })?,
        };
        payload.validate()?;
        Ok(payload)
    }
}

fn read_u8(reader: &mut CborReader<'_>, field: &'static str) -> Result<u8, BatchAcceptError> {
    u8::try_from(reader.read_uint()?).map_err(|_| BatchAcceptError::FieldOutOfBounds { field })
}

fn read_u32(reader: &mut CborReader<'_>, field: &'static str) -> Result<u32, BatchAcceptError> {
    u32::try_from(reader.read_uint()?).map_err(|_| BatchAcceptError::FieldOutOfBounds { field })
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{
        BatchAcceptError, BatchAcceptPayload, CollisionPolicy, FileDecision, OfferDecision,
    };

    fn sample() -> BatchAcceptPayload {
        BatchAcceptPayload {
            batch_uuid: [1u8; 16],
            decisions: vec![
                FileDecision {
                    stream_uuid: [2u8; 16],
                    decision: OfferDecision::Accept,
                    collision_policy: CollisionPolicy::Rename,
                    resolved_display_name: Some("a (1).txt".to_owned()),
                    rejection_reason_code: None,
                },
                FileDecision {
                    stream_uuid: [3u8; 16],
                    decision: OfferDecision::Reject,
                    collision_policy: CollisionPolicy::Reject,
                    resolved_display_name: None,
                    rejection_reason_code: Some(9),
                },
            ],
            receiver_free_bytes: Some(1_000_000),
            response_flags: 0,
        }
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let accept = sample();
        let bytes = accept.encode().expect("valid payload encodes");
        let decoded = BatchAcceptPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, accept);
    }

    #[test]
    fn empty_decisions_round_trips() {
        let mut accept = sample();
        accept.decisions.clear();
        accept.receiver_free_bytes = None;
        let bytes = accept.encode().expect("valid payload encodes");
        let decoded = BatchAcceptPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, accept);
    }

    #[test]
    fn decode_rejects_unknown_decision_value() {
        // {1: [16 zero bytes], 2: 9, 3: 0} — 9 is not a valid decision.
        let mut bytes = vec![0xA3, 0x01, 0x50];
        bytes.extend_from_slice(&[0u8; 16]);
        bytes.extend_from_slice(&[0x02, 0x09, 0x03, 0x00]);
        assert!(matches!(
            FileDecision::decode(&mut super::CborReader::new(&bytes)),
            Err(BatchAcceptError::UnknownEnumValue(9, "decision"))
        ));
    }

    #[test]
    fn decode_rejects_missing_mandatory_key() {
        let bytes = vec![0xA0];
        assert!(matches!(
            BatchAcceptPayload::decode(&bytes),
            Err(BatchAcceptError::MissingKey {
                context: "batch_accept",
                key: 1
            })
        ));
    }
}

#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    use super::BatchAcceptPayload;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        /// The BATCH_ACCEPT decoder must never panic on arbitrary bytes.
        #[test]
        fn decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..600)) {
            let _ = BatchAcceptPayload::decode(&bytes);
        }
    }
}

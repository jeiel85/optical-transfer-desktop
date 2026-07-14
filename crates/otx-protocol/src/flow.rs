//! Deterministic `FLOW` (`0x23`) payload encoding (`docs/19_PAYLOAD_SCHEMAS.md` §14).

use crate::cbor::{CborError, CborReader, write_map_header, write_text, write_uint};

const MAX_TEXT_DETAIL_BYTES: usize = 128;

/// `FLOW` operation registry (`docs/19` §14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowOperation {
    /// Pause the targeted stream.
    PauseStream,
    /// Resume the targeted stream.
    ResumeStream,
    /// Pause every stream.
    PauseAll,
    /// Resume every stream.
    ResumeAll,
    /// Set the target FPS (value is FPS ×100).
    SetTargetFps,
    /// Request a specific optical profile.
    RequestProfile,
    /// Report low local disk space (value is remaining bytes).
    LowDisk,
    /// Report the receiver is busy (value is a suggested pause in milliseconds).
    ReceiverBusy,
}

impl FlowOperation {
    const fn to_wire(self) -> u8 {
        match self {
            Self::PauseStream => 0,
            Self::ResumeStream => 1,
            Self::PauseAll => 2,
            Self::ResumeAll => 3,
            Self::SetTargetFps => 4,
            Self::RequestProfile => 5,
            Self::LowDisk => 6,
            Self::ReceiverBusy => 7,
        }
    }

    const fn from_wire(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::PauseStream),
            1 => Some(Self::ResumeStream),
            2 => Some(Self::PauseAll),
            3 => Some(Self::ResumeAll),
            4 => Some(Self::SetTargetFps),
            5 => Some(Self::RequestProfile),
            6 => Some(Self::LowDisk),
            7 => Some(Self::ReceiverBusy),
            _ => None,
        }
    }
}

/// Deterministic `FLOW` payload (`docs/19` §14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowPayload {
    /// Key 1: which flow operation this frame requests.
    pub operation: FlowOperation,
    /// Key 2: target stream ID; zero means every stream.
    pub target_stream_id: u32,
    /// Key 3: request identifier, echoed by any response.
    pub request_id: u32,
    /// Key 4: operation-specific numeric value (FPS, byte count, or pause milliseconds).
    pub value: Option<u64>,
    /// Key 5: requested optical profile ID.
    pub profile_id: Option<u16>,
    /// Key 6: reason or error code.
    pub reason_code: Option<u32>,
    /// Key 7: non-sensitive text detail, max 128 bytes.
    pub text_detail: Option<String>,
}

/// Errors validating or decoding a [`FlowPayload`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FlowError {
    /// Underlying CBOR structural error.
    #[error(transparent)]
    Cbor(#[from] CborError),
    /// A field's value is outside its declared bound.
    #[error("field {field} is outside its declared bounds")]
    FieldOutOfBounds {
        /// Name of the offending field.
        field: &'static str,
    },
    /// The `operation` field held a value outside the registry in `docs/19` §14.
    #[error("unknown FLOW operation {0}")]
    UnknownOperation(u8),
    /// A key not in `1..=7` appeared in the map.
    #[error("unknown FLOW field key {0}")]
    UnknownKey(u64),
    /// A mandatory key was absent.
    #[error("missing mandatory FLOW field key {0}")]
    MissingKey(u64),
}

impl FlowPayload {
    /// Validates field bounds (`docs/19` §14).
    ///
    /// # Errors
    /// Returns [`FlowError::FieldOutOfBounds`] naming the first violated field.
    pub const fn validate(&self) -> Result<(), FlowError> {
        if let Some(detail) = &self.text_detail
            && detail.len() > MAX_TEXT_DETAIL_BYTES
        {
            return Err(FlowError::FieldOutOfBounds {
                field: "text_detail",
            });
        }
        Ok(())
    }

    /// Encodes this payload as canonical deterministic CBOR.
    ///
    /// # Errors
    /// Returns [`FlowError::FieldOutOfBounds`] if a field fails [`Self::validate`].
    pub fn encode(&self) -> Result<Vec<u8>, FlowError> {
        self.validate()?;

        let entry_count = 3
            + usize::from(self.value.is_some())
            + usize::from(self.profile_id.is_some())
            + usize::from(self.reason_code.is_some())
            + usize::from(self.text_detail.is_some());
        let mut out = Vec::new();
        write_map_header(&mut out, entry_count);

        write_uint(&mut out, 1);
        write_uint(&mut out, u64::from(self.operation.to_wire()));
        write_uint(&mut out, 2);
        write_uint(&mut out, u64::from(self.target_stream_id));
        write_uint(&mut out, 3);
        write_uint(&mut out, u64::from(self.request_id));
        if let Some(value) = self.value {
            write_uint(&mut out, 4);
            write_uint(&mut out, value);
        }
        if let Some(profile_id) = self.profile_id {
            write_uint(&mut out, 5);
            write_uint(&mut out, u64::from(profile_id));
        }
        if let Some(reason_code) = self.reason_code {
            write_uint(&mut out, 6);
            write_uint(&mut out, u64::from(reason_code));
        }
        if let Some(detail) = &self.text_detail {
            write_uint(&mut out, 7);
            write_text(&mut out, detail);
        }

        Ok(out)
    }

    /// Decodes and validates a canonical `FLOW` payload.
    ///
    /// # Errors
    /// Returns [`FlowError`] for any structural, ordering, or bounds violation.
    pub fn decode(bytes: &[u8]) -> Result<Self, FlowError> {
        let mut reader = CborReader::new(bytes);
        let entry_count = reader.read_map_header()?;

        let mut operation: Option<FlowOperation> = None;
        let mut target_stream_id: Option<u32> = None;
        let mut request_id: Option<u32> = None;
        let mut value: Option<u64> = None;
        let mut profile_id: Option<u16> = None;
        let mut reason_code: Option<u32> = None;
        let mut text_detail: Option<String> = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => {
                    let raw = u8::try_from(reader.read_uint()?)
                        .map_err(|_| FlowError::FieldOutOfBounds { field: "operation" })?;
                    operation = Some(
                        FlowOperation::from_wire(raw).ok_or(FlowError::UnknownOperation(raw))?,
                    );
                }
                2 => {
                    target_stream_id = Some(u32::try_from(reader.read_uint()?).map_err(|_| {
                        FlowError::FieldOutOfBounds {
                            field: "target_stream_id",
                        }
                    })?);
                }
                3 => {
                    request_id = Some(u32::try_from(reader.read_uint()?).map_err(|_| {
                        FlowError::FieldOutOfBounds {
                            field: "request_id",
                        }
                    })?);
                }
                4 => value = Some(reader.read_uint()?),
                5 => {
                    profile_id = Some(u16::try_from(reader.read_uint()?).map_err(|_| {
                        FlowError::FieldOutOfBounds {
                            field: "profile_id",
                        }
                    })?);
                }
                6 => {
                    reason_code = Some(u32::try_from(reader.read_uint()?).map_err(|_| {
                        FlowError::FieldOutOfBounds {
                            field: "reason_code",
                        }
                    })?);
                }
                7 => text_detail = Some(reader.read_text()?.to_owned()),
                other => return Err(FlowError::UnknownKey(other)),
            }
        }
        reader.expect_exhausted()?;

        let payload = Self {
            operation: operation.ok_or(FlowError::MissingKey(1))?,
            target_stream_id: target_stream_id.ok_or(FlowError::MissingKey(2))?,
            request_id: request_id.ok_or(FlowError::MissingKey(3))?,
            value,
            profile_id,
            reason_code,
            text_detail,
        };
        payload.validate()?;
        Ok(payload)
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{FlowError, FlowOperation, FlowPayload};

    fn sample() -> FlowPayload {
        FlowPayload {
            operation: FlowOperation::SetTargetFps,
            target_stream_id: 0,
            request_id: 1,
            value: Some(500),
            profile_id: None,
            reason_code: None,
            text_detail: None,
        }
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let flow = sample();
        let bytes = flow.encode().expect("valid payload encodes");
        let decoded = FlowPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, flow);
    }

    #[test]
    fn all_optional_fields_present_round_trips() {
        let flow = FlowPayload {
            operation: FlowOperation::ReceiverBusy,
            target_stream_id: 7,
            request_id: 2,
            value: Some(250),
            profile_id: Some(0x0101),
            reason_code: Some(9),
            text_detail: Some("busy".to_owned()),
        };
        let bytes = flow.encode().expect("valid payload encodes");
        let decoded = FlowPayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, flow);
    }

    #[test]
    fn rejects_text_detail_over_bound() {
        let mut flow = sample();
        flow.text_detail = Some("x".repeat(129));
        assert!(matches!(
            flow.validate(),
            Err(FlowError::FieldOutOfBounds {
                field: "text_detail"
            })
        ));
    }

    #[test]
    fn decode_rejects_unknown_operation_value() {
        // {1: 9, 2: 0, 3: 0} — 9 is not in the FLOW operation registry.
        let bytes = vec![0xA3, 0x01, 0x09, 0x02, 0x00, 0x03, 0x00];
        assert!(matches!(
            FlowPayload::decode(&bytes),
            Err(FlowError::UnknownOperation(9))
        ));
    }

    #[test]
    fn decode_rejects_missing_mandatory_key() {
        let bytes = vec![0xA0];
        assert!(matches!(
            FlowPayload::decode(&bytes),
            Err(FlowError::MissingKey(1))
        ));
    }
}

#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    use super::FlowPayload;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        /// The FLOW decoder must never panic on arbitrary bytes.
        #[test]
        fn decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
            let _ = FlowPayload::decode(&bytes);
        }
    }
}

//! Deterministic `CAPS_UPDATE` (`0x06`) payload encoding (`docs/19_PAYLOAD_SCHEMAS.md` §8).

use crate::cbor::{CborError, CborReader, write_map_header, write_uint};

/// Why a `CAPS_UPDATE` was proposed (`docs/19` §8 key 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapsUpdateReason {
    /// Proposed as the result of a calibration sweep.
    Calibration,
    /// Proposed because link quality degraded.
    QualityDown,
    /// Proposed after a stability window following recovery.
    StableUp,
    /// Proposed at explicit user request.
    User,
    /// Proposed due to a thermal constraint.
    Thermal,
}

impl CapsUpdateReason {
    const fn to_wire(self) -> u8 {
        match self {
            Self::Calibration => 0,
            Self::QualityDown => 1,
            Self::StableUp => 2,
            Self::User => 3,
            Self::Thermal => 4,
        }
    }

    const fn from_wire(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Calibration),
            1 => Some(Self::QualityDown),
            2 => Some(Self::StableUp),
            3 => Some(Self::User),
            4 => Some(Self::Thermal),
            _ => None,
        }
    }
}

/// Whether a `CAPS_UPDATE` frame is proposing or responding to a change (`docs/19` §8 key 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapsUpdateResponse {
    /// This frame proposes a new profile/rate.
    Proposal,
    /// This frame accepts a previously proposed update ID.
    Accept,
    /// This frame rejects a previously proposed update ID.
    Reject,
}

impl CapsUpdateResponse {
    const fn to_wire(self) -> u8 {
        match self {
            Self::Proposal => 0,
            Self::Accept => 1,
            Self::Reject => 2,
        }
    }

    const fn from_wire(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Proposal),
            1 => Some(Self::Accept),
            2 => Some(Self::Reject),
            _ => None,
        }
    }
}

/// Deterministic `CAPS_UPDATE` payload (`docs/19` §8). Both sides continue the old profile until
/// the update is acknowledged (`docs/03_PROTOCOL_SPECIFICATION.md` §8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapsUpdatePayload {
    /// Key 1: update identifier; a proposal and its response share the same ID.
    pub update_id: u32,
    /// Key 2: proposed or accepted optical profile ID.
    pub profile_id: u16,
    /// Key 3: sequence (in the sender's direction) at which the update activates.
    pub activation_sequence: u32,
    /// Key 4: target frames per second ×100.
    pub target_fps_x100: u16,
    /// Key 5: minimum frame hold time in milliseconds.
    pub minimum_frame_hold_ms: u16,
    /// Key 6: why this update was proposed.
    pub reason: CapsUpdateReason,
    /// Key 7: whether this frame is a proposal, acceptance, or rejection.
    pub response: CapsUpdateResponse,
}

/// Errors decoding a [`CapsUpdatePayload`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CapsUpdateError {
    /// Underlying CBOR structural error.
    #[error(transparent)]
    Cbor(#[from] CborError),
    /// A field's value did not fit its declared width.
    #[error("field {field} is outside its declared bounds")]
    FieldOutOfBounds {
        /// Name of the offending field.
        field: &'static str,
    },
    /// The `reason` field held a value outside `docs/19` §8's registry.
    #[error("unknown CAPS_UPDATE reason {0}")]
    UnknownReason(u8),
    /// The `response` field held a value outside `docs/19` §8's registry.
    #[error("unknown CAPS_UPDATE response {0}")]
    UnknownResponse(u8),
    /// A key not in `1..=7` appeared in the map.
    #[error("unknown CAPS_UPDATE field key {0}")]
    UnknownKey(u64),
    /// A mandatory key was absent.
    #[error("missing mandatory CAPS_UPDATE field key {0}")]
    MissingKey(u64),
}

impl CapsUpdatePayload {
    /// Encodes this payload as canonical deterministic CBOR.
    ///
    /// # Errors
    /// This payload has no field-specific bounds beyond its wire widths, so encoding never fails
    /// once constructed with in-range Rust integer types.
    pub fn encode(&self) -> Result<Vec<u8>, CapsUpdateError> {
        let mut out = Vec::new();
        write_map_header(&mut out, 7);
        write_uint(&mut out, 1);
        write_uint(&mut out, u64::from(self.update_id));
        write_uint(&mut out, 2);
        write_uint(&mut out, u64::from(self.profile_id));
        write_uint(&mut out, 3);
        write_uint(&mut out, u64::from(self.activation_sequence));
        write_uint(&mut out, 4);
        write_uint(&mut out, u64::from(self.target_fps_x100));
        write_uint(&mut out, 5);
        write_uint(&mut out, u64::from(self.minimum_frame_hold_ms));
        write_uint(&mut out, 6);
        write_uint(&mut out, u64::from(self.reason.to_wire()));
        write_uint(&mut out, 7);
        write_uint(&mut out, u64::from(self.response.to_wire()));

        Ok(out)
    }

    /// Decodes a canonical `CAPS_UPDATE` payload.
    ///
    /// # Errors
    /// Returns [`CapsUpdateError`] for any structural, ordering, or bounds violation.
    pub fn decode(bytes: &[u8]) -> Result<Self, CapsUpdateError> {
        let mut reader = CborReader::new(bytes);
        let entry_count = reader.read_map_header()?;

        let mut update_id = None;
        let mut profile_id = None;
        let mut activation_sequence = None;
        let mut target_fps_x100 = None;
        let mut minimum_frame_hold_ms = None;
        let mut reason = None;
        let mut response = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => update_id = Some(read_u32(&mut reader, "update_id")?),
                2 => profile_id = Some(read_u16(&mut reader, "profile_id")?),
                3 => activation_sequence = Some(read_u32(&mut reader, "activation_sequence")?),
                4 => target_fps_x100 = Some(read_u16(&mut reader, "target_fps_x100")?),
                5 => minimum_frame_hold_ms = Some(read_u16(&mut reader, "minimum_frame_hold_ms")?),
                6 => {
                    let raw = read_u8(&mut reader, "reason")?;
                    reason = Some(
                        CapsUpdateReason::from_wire(raw)
                            .ok_or(CapsUpdateError::UnknownReason(raw))?,
                    );
                }
                7 => {
                    let raw = read_u8(&mut reader, "response")?;
                    response = Some(
                        CapsUpdateResponse::from_wire(raw)
                            .ok_or(CapsUpdateError::UnknownResponse(raw))?,
                    );
                }
                other => return Err(CapsUpdateError::UnknownKey(other)),
            }
        }
        reader.expect_exhausted()?;

        Ok(Self {
            update_id: update_id.ok_or(CapsUpdateError::MissingKey(1))?,
            profile_id: profile_id.ok_or(CapsUpdateError::MissingKey(2))?,
            activation_sequence: activation_sequence.ok_or(CapsUpdateError::MissingKey(3))?,
            target_fps_x100: target_fps_x100.ok_or(CapsUpdateError::MissingKey(4))?,
            minimum_frame_hold_ms: minimum_frame_hold_ms.ok_or(CapsUpdateError::MissingKey(5))?,
            reason: reason.ok_or(CapsUpdateError::MissingKey(6))?,
            response: response.ok_or(CapsUpdateError::MissingKey(7))?,
        })
    }
}

fn read_u8(reader: &mut CborReader<'_>, field: &'static str) -> Result<u8, CapsUpdateError> {
    u8::try_from(reader.read_uint()?).map_err(|_| CapsUpdateError::FieldOutOfBounds { field })
}

fn read_u16(reader: &mut CborReader<'_>, field: &'static str) -> Result<u16, CapsUpdateError> {
    u16::try_from(reader.read_uint()?).map_err(|_| CapsUpdateError::FieldOutOfBounds { field })
}

fn read_u32(reader: &mut CborReader<'_>, field: &'static str) -> Result<u32, CapsUpdateError> {
    u32::try_from(reader.read_uint()?).map_err(|_| CapsUpdateError::FieldOutOfBounds { field })
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{CapsUpdateError, CapsUpdatePayload, CapsUpdateReason, CapsUpdateResponse};

    fn sample() -> CapsUpdatePayload {
        CapsUpdatePayload {
            update_id: 1,
            profile_id: 0x0103,
            activation_sequence: 500,
            target_fps_x100: 1000,
            minimum_frame_hold_ms: 100,
            reason: CapsUpdateReason::StableUp,
            response: CapsUpdateResponse::Proposal,
        }
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let update = sample();
        let bytes = update.encode().expect("valid payload encodes");
        let decoded = CapsUpdatePayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, update);
    }

    #[test]
    fn decode_rejects_unknown_reason_value() {
        // {1:0,2:0,3:0,4:0,5:0,6:9,7:0} — 9 is not a valid reason.
        let bytes = vec![
            0xA7, 0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00, 0x05, 0x00, 0x06, 0x09, 0x07,
            0x00,
        ];
        assert!(matches!(
            CapsUpdatePayload::decode(&bytes),
            Err(CapsUpdateError::UnknownReason(9))
        ));
    }

    #[test]
    fn decode_rejects_missing_mandatory_key() {
        let bytes = vec![0xA0];
        assert!(matches!(
            CapsUpdatePayload::decode(&bytes),
            Err(CapsUpdateError::MissingKey(1))
        ));
    }
}

#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    use super::CapsUpdatePayload;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        /// The CAPS_UPDATE decoder must never panic on arbitrary bytes.
        #[test]
        fn decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
            let _ = CapsUpdatePayload::decode(&bytes);
        }
    }
}

//! Deterministic `CALIBRATE` (`0x04`) payload encoding (`docs/19_PAYLOAD_SCHEMAS.md` §6).

use crate::cbor::{CborError, CborReader, write_map_header, write_uint};

const MAX_PERMILLE: u16 = 1000;

/// Calibration phase (`docs/19` §6 key 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalibrationPhase {
    /// Calibration is starting.
    Begin,
    /// A sample measurement is being reported.
    Sample,
    /// The final result is being reported.
    Result,
    /// Calibration was aborted.
    Abort,
}

impl CalibrationPhase {
    const fn to_wire(self) -> u8 {
        match self {
            Self::Begin => 0,
            Self::Sample => 1,
            Self::Result => 2,
            Self::Abort => 3,
        }
    }

    const fn from_wire(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Begin),
            1 => Some(Self::Sample),
            2 => Some(Self::Result),
            3 => Some(Self::Abort),
            _ => None,
        }
    }
}

/// Deterministic `CALIBRATE` payload (`docs/19` §6). Result reports are advisory; both peers must
/// still explicitly agree through `CAPS_UPDATE` before changing the active profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalibratePayload {
    /// Key 1: calibration epoch.
    pub calibration_epoch: u32,
    /// Key 2: which phase this report describes.
    pub phase: CalibrationPhase,
    /// Key 3: profile ID under test.
    pub profile_id: u16,
    /// Key 4: displayed pattern ID.
    pub pattern_id: u16,
    /// Key 5: capture rate, frames per second ×100.
    pub capture_fps_x100: u16,
    /// Key 6: decode rate, frames per second ×100.
    pub decode_fps_x100: u16,
    /// Key 7: decode success rate in permille (0-1000).
    pub success_permille: u16,
    /// Key 8: measured QR width in pixels.
    pub qr_width_px: u16,
    /// Key 9: measured QR height in pixels.
    pub qr_height_px: u16,
    /// Key 10: measured module size in pixels ×100.
    pub module_pixels_x100: u16,
    /// Key 11: blur score in permille (0-1000).
    pub blur_score_permille: u16,
    /// Key 12: dark clipping in permille (0-1000).
    pub dark_clipping_permille: u16,
    /// Key 13: bright clipping in permille (0-1000).
    pub bright_clipping_permille: u16,
    /// Key 14: median decode duration in microseconds.
    pub median_decode_us: u32,
    /// Key 15: reserved flag bits.
    pub flags: u32,
}

/// Errors validating or decoding a [`CalibratePayload`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CalibrateError {
    /// Underlying CBOR structural error.
    #[error(transparent)]
    Cbor(#[from] CborError),
    /// A field's value is outside its declared bound.
    #[error("field {field} is outside its declared bounds")]
    FieldOutOfBounds {
        /// Name of the offending field.
        field: &'static str,
    },
    /// The `phase` field held a value outside `docs/19` §6's registry.
    #[error("unknown calibration phase {0}")]
    UnknownPhase(u8),
    /// A key not in `1..=15` appeared in the map.
    #[error("unknown CALIBRATE field key {0}")]
    UnknownKey(u64),
    /// A mandatory key was absent.
    #[error("missing mandatory CALIBRATE field key {0}")]
    MissingKey(u64),
}

impl CalibratePayload {
    /// Validates field bounds (`docs/19` §6).
    ///
    /// # Errors
    /// Returns [`CalibrateError::FieldOutOfBounds`] naming the first violated field.
    pub const fn validate(&self) -> Result<(), CalibrateError> {
        if self.success_permille > MAX_PERMILLE {
            return Err(CalibrateError::FieldOutOfBounds {
                field: "success_permille",
            });
        }
        if self.blur_score_permille > MAX_PERMILLE {
            return Err(CalibrateError::FieldOutOfBounds {
                field: "blur_score_permille",
            });
        }
        if self.dark_clipping_permille > MAX_PERMILLE {
            return Err(CalibrateError::FieldOutOfBounds {
                field: "dark_clipping_permille",
            });
        }
        if self.bright_clipping_permille > MAX_PERMILLE {
            return Err(CalibrateError::FieldOutOfBounds {
                field: "bright_clipping_permille",
            });
        }
        Ok(())
    }

    /// Encodes this payload as canonical deterministic CBOR.
    ///
    /// # Errors
    /// Returns [`CalibrateError::FieldOutOfBounds`] if a field fails [`Self::validate`].
    pub fn encode(&self) -> Result<Vec<u8>, CalibrateError> {
        self.validate()?;

        let mut out = Vec::new();
        write_map_header(&mut out, 15);
        write_uint(&mut out, 1);
        write_uint(&mut out, u64::from(self.calibration_epoch));
        write_uint(&mut out, 2);
        write_uint(&mut out, u64::from(self.phase.to_wire()));
        write_uint(&mut out, 3);
        write_uint(&mut out, u64::from(self.profile_id));
        write_uint(&mut out, 4);
        write_uint(&mut out, u64::from(self.pattern_id));
        write_uint(&mut out, 5);
        write_uint(&mut out, u64::from(self.capture_fps_x100));
        write_uint(&mut out, 6);
        write_uint(&mut out, u64::from(self.decode_fps_x100));
        write_uint(&mut out, 7);
        write_uint(&mut out, u64::from(self.success_permille));
        write_uint(&mut out, 8);
        write_uint(&mut out, u64::from(self.qr_width_px));
        write_uint(&mut out, 9);
        write_uint(&mut out, u64::from(self.qr_height_px));
        write_uint(&mut out, 10);
        write_uint(&mut out, u64::from(self.module_pixels_x100));
        write_uint(&mut out, 11);
        write_uint(&mut out, u64::from(self.blur_score_permille));
        write_uint(&mut out, 12);
        write_uint(&mut out, u64::from(self.dark_clipping_permille));
        write_uint(&mut out, 13);
        write_uint(&mut out, u64::from(self.bright_clipping_permille));
        write_uint(&mut out, 14);
        write_uint(&mut out, u64::from(self.median_decode_us));
        write_uint(&mut out, 15);
        write_uint(&mut out, u64::from(self.flags));

        Ok(out)
    }

    /// Decodes and validates a canonical `CALIBRATE` payload.
    ///
    /// # Errors
    /// Returns [`CalibrateError`] for any structural, ordering, or bounds violation.
    #[allow(
        clippy::too_many_lines,
        reason = "15 mandatory flat scalar fields; splitting would obscure the 1:1 key mapping"
    )]
    pub fn decode(bytes: &[u8]) -> Result<Self, CalibrateError> {
        let mut reader = CborReader::new(bytes);
        let entry_count = reader.read_map_header()?;

        let mut calibration_epoch = None;
        let mut phase = None;
        let mut profile_id = None;
        let mut pattern_id = None;
        let mut capture_fps_x100 = None;
        let mut decode_fps_x100 = None;
        let mut success_permille = None;
        let mut qr_width_px = None;
        let mut qr_height_px = None;
        let mut module_pixels_x100 = None;
        let mut blur_score_permille = None;
        let mut dark_clipping_permille = None;
        let mut bright_clipping_permille = None;
        let mut median_decode_us = None;
        let mut flags = None;

        let mut previous_key: Option<u64> = None;
        for _ in 0..entry_count {
            let key = reader.read_map_key_after(previous_key)?;
            previous_key = Some(key);
            match key {
                1 => calibration_epoch = Some(read_u32(&mut reader, "calibration_epoch")?),
                2 => {
                    let raw = read_u8(&mut reader, "phase")?;
                    phase = Some(
                        CalibrationPhase::from_wire(raw)
                            .ok_or(CalibrateError::UnknownPhase(raw))?,
                    );
                }
                3 => profile_id = Some(read_u16(&mut reader, "profile_id")?),
                4 => pattern_id = Some(read_u16(&mut reader, "pattern_id")?),
                5 => capture_fps_x100 = Some(read_u16(&mut reader, "capture_fps_x100")?),
                6 => decode_fps_x100 = Some(read_u16(&mut reader, "decode_fps_x100")?),
                7 => success_permille = Some(read_u16(&mut reader, "success_permille")?),
                8 => qr_width_px = Some(read_u16(&mut reader, "qr_width_px")?),
                9 => qr_height_px = Some(read_u16(&mut reader, "qr_height_px")?),
                10 => module_pixels_x100 = Some(read_u16(&mut reader, "module_pixels_x100")?),
                11 => blur_score_permille = Some(read_u16(&mut reader, "blur_score_permille")?),
                12 => {
                    dark_clipping_permille = Some(read_u16(&mut reader, "dark_clipping_permille")?);
                }
                13 => {
                    bright_clipping_permille =
                        Some(read_u16(&mut reader, "bright_clipping_permille")?);
                }
                14 => median_decode_us = Some(read_u32(&mut reader, "median_decode_us")?),
                15 => flags = Some(read_u32(&mut reader, "flags")?),
                other => return Err(CalibrateError::UnknownKey(other)),
            }
        }
        reader.expect_exhausted()?;

        let payload = Self {
            calibration_epoch: calibration_epoch.ok_or(CalibrateError::MissingKey(1))?,
            phase: phase.ok_or(CalibrateError::MissingKey(2))?,
            profile_id: profile_id.ok_or(CalibrateError::MissingKey(3))?,
            pattern_id: pattern_id.ok_or(CalibrateError::MissingKey(4))?,
            capture_fps_x100: capture_fps_x100.ok_or(CalibrateError::MissingKey(5))?,
            decode_fps_x100: decode_fps_x100.ok_or(CalibrateError::MissingKey(6))?,
            success_permille: success_permille.ok_or(CalibrateError::MissingKey(7))?,
            qr_width_px: qr_width_px.ok_or(CalibrateError::MissingKey(8))?,
            qr_height_px: qr_height_px.ok_or(CalibrateError::MissingKey(9))?,
            module_pixels_x100: module_pixels_x100.ok_or(CalibrateError::MissingKey(10))?,
            blur_score_permille: blur_score_permille.ok_or(CalibrateError::MissingKey(11))?,
            dark_clipping_permille: dark_clipping_permille.ok_or(CalibrateError::MissingKey(12))?,
            bright_clipping_permille: bright_clipping_permille
                .ok_or(CalibrateError::MissingKey(13))?,
            median_decode_us: median_decode_us.ok_or(CalibrateError::MissingKey(14))?,
            flags: flags.ok_or(CalibrateError::MissingKey(15))?,
        };
        payload.validate()?;
        Ok(payload)
    }
}

fn read_u8(reader: &mut CborReader<'_>, field: &'static str) -> Result<u8, CalibrateError> {
    u8::try_from(reader.read_uint()?).map_err(|_| CalibrateError::FieldOutOfBounds { field })
}

fn read_u16(reader: &mut CborReader<'_>, field: &'static str) -> Result<u16, CalibrateError> {
    u16::try_from(reader.read_uint()?).map_err(|_| CalibrateError::FieldOutOfBounds { field })
}

fn read_u32(reader: &mut CborReader<'_>, field: &'static str) -> Result<u32, CalibrateError> {
    u32::try_from(reader.read_uint()?).map_err(|_| CalibrateError::FieldOutOfBounds { field })
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{CalibrateError, CalibratePayload, CalibrationPhase};

    fn sample() -> CalibratePayload {
        CalibratePayload {
            calibration_epoch: 1,
            phase: CalibrationPhase::Sample,
            profile_id: 0x0102,
            pattern_id: 3,
            capture_fps_x100: 3000,
            decode_fps_x100: 2900,
            success_permille: 980,
            qr_width_px: 640,
            qr_height_px: 640,
            module_pixels_x100: 1200,
            blur_score_permille: 50,
            dark_clipping_permille: 0,
            bright_clipping_permille: 0,
            median_decode_us: 3800,
            flags: 0,
        }
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let calibrate = sample();
        let bytes = calibrate.encode().expect("valid payload encodes");
        let decoded = CalibratePayload::decode(&bytes).expect("valid payload decodes");
        assert_eq!(decoded, calibrate);
    }

    #[test]
    fn rejects_success_permille_over_bound() {
        let mut calibrate = sample();
        calibrate.success_permille = 1001;
        assert!(matches!(
            calibrate.validate(),
            Err(CalibrateError::FieldOutOfBounds {
                field: "success_permille"
            })
        ));
    }

    #[test]
    fn decode_rejects_unknown_phase_value() {
        // {1: 0, 2: 9} — 9 is not a valid calibration phase.
        let bytes = vec![0xA2, 0x01, 0x00, 0x02, 0x09];
        assert!(matches!(
            CalibratePayload::decode(&bytes),
            Err(CalibrateError::UnknownPhase(9))
        ));
    }

    #[test]
    fn decode_rejects_missing_mandatory_key() {
        let bytes = vec![0xA0];
        assert!(matches!(
            CalibratePayload::decode(&bytes),
            Err(CalibrateError::MissingKey(1))
        ));
    }
}

#[cfg(test)]
mod proptests {
    use proptest::prelude::*;

    use super::CalibratePayload;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        /// The CALIBRATE decoder must never panic on arbitrary bytes.
        #[test]
        fn decode_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
            let _ = CalibratePayload::decode(&bytes);
        }
    }
}

//! Camera compatibility record (`docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §16): "for every tested
//! device, record..." a small JSON document. This record is development evidence, not telemetry.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::pipeline::{DEFAULT_NEAR_BLACK_LUMINANCE_THRESHOLD, is_near_black};
use crate::{
    CameraBackend, CameraDescriptor, CameraError, CameraFormat, CameraOpenRequest, CameraStream,
    CapturedFrame, release_reopen_preflight,
};

/// How long the Phase 1 readiness check waits for frames to arrive before giving up
/// (`docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §10 Phase 1: "verify frames arrive for two
/// seconds").
pub const DEFAULT_READINESS_WINDOW: Duration = Duration::from_secs(2);

/// Upper bound on frames collected during the Phase 1 readiness window.
///
/// A real camera cannot exceed this at any plausible frame rate within
/// [`DEFAULT_READINESS_WINDOW`]; the bound exists only so a misbehaving stream that returns
/// frames instantly cannot turn the readiness loop into an unbounded one.
pub const DEFAULT_MAX_READINESS_FRAMES: u32 = 600;

/// A per-device compatibility record (`docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §16 JSON schema).
/// This is development evidence, not telemetry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraCompatibilityRecord {
    /// Human-readable vendor/model label for the tested device.
    pub vendor_model: String,
    /// Operating system build under test. Not determinable from the [`CameraBackend`] contract,
    /// so callers supply it directly.
    pub os_build: String,
    /// Which [`CameraBackend`] adapter produced this record (`docs/04` §3.3).
    pub backend: String,
    /// Driver identifier or version string, when known. Not determinable from the
    /// [`CameraBackend`] contract, so callers supply it directly.
    pub driver: String,
    /// Every capture format string (`"WIDTHxHEIGHT@FPS"`) exercised while building this record.
    pub formats_tested: Vec<String>,
    /// The capture format actually negotiated and used for the readiness checks.
    pub selected_format: String,
    /// Whether [`release_reopen_preflight`] succeeded for this device (`docs/04` §10 Phase 1).
    pub release_reopen_ok: bool,
    /// Name of the decode profile this record was evaluated under (`docs/04` §9.1). Not
    /// determined here; callers supply it directly.
    pub decode_profile: String,
    /// Median verified throughput in KiB/s. Phase 1 readiness checks do not measure throughput,
    /// so this defaults to `0` until a later calibration phase (`docs/04` §10 Phases 3-4)
    /// populates it.
    pub median_verified_kib_s: u64,
    /// Free-form notes, including any near-black/privacy-shutter finding from Phase 1.
    pub notes: String,
}

impl CameraCompatibilityRecord {
    /// Runs `docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §10 Phase 1 camera-readiness checks against
    /// `backend` and populates a record from the results: opens `request`, waits up to
    /// [`DEFAULT_READINESS_WINDOW`] for frames to arrive, evaluates the most recently observed
    /// frame with the near-black/privacy-shutter heuristic (`docs/04` §10 Phase 1: "detect
    /// privacy shutter or near-black image heuristically"), and then runs
    /// [`release_reopen_preflight`] (`docs/04` §10 Phase 1: "verify the camera can be released
    /// and reopened").
    ///
    /// `vendor_model` and `backend` are taken from `descriptor`; `os_build`, `driver`, and
    /// `decode_profile` are not determinable from the [`CameraBackend`]/[`CameraDescriptor`]
    /// contracts, so callers supply them directly.
    ///
    /// # Errors
    /// Returns a [`CameraError`] if the baseline open fails, or if reading a frame fails with
    /// anything other than [`CameraError::Timeout`]. See [`release_reopen_preflight`] for how
    /// open/close failures during the release/reopen step itself are folded into
    /// `release_reopen_ok` rather than propagated as an error.
    pub async fn from_phase1_checks(
        backend: &dyn CameraBackend,
        descriptor: &CameraDescriptor,
        request: CameraOpenRequest,
        os_build: String,
        driver: String,
        decode_profile: String,
    ) -> Result<Self, CameraError> {
        let mut stream = backend.open(request.clone()).await?;
        let selected_format = format_label(stream.active_format());

        let readiness_result = collect_readiness_frames(
            stream.as_mut(),
            DEFAULT_READINESS_WINDOW,
            DEFAULT_MAX_READINESS_FRAMES,
        )
        .await;
        // Always attempt to release the device, even if readiness itself failed, but let the
        // more informative readiness error take priority in what gets returned.
        let close_result = stream.close().await;
        let (frame_count, last_frame) = readiness_result?;
        close_result?;

        let mut notes = String::new();
        if frame_count == 0 {
            notes.push_str("no frames observed within the phase-1 readiness window; ");
        } else if let Some(frame) = &last_frame {
            match is_near_black(frame, DEFAULT_NEAR_BLACK_LUMINANCE_THRESHOLD) {
                Some(true) => notes
                    .push_str("near-black frame detected (privacy shutter engaged or lens covered); "),
                Some(false) => {}
                None => notes.push_str(
                    "near-black check skipped: compressed (MJPEG) frame cannot be measured cheaply; ",
                ),
            }
        }

        let release_reopen_ok = release_reopen_preflight(backend, request).await?;

        Ok(Self {
            vendor_model: descriptor.display_name.clone(),
            os_build,
            backend: descriptor.backend.0.clone(),
            driver,
            formats_tested: vec![selected_format.clone()],
            selected_format,
            release_reopen_ok,
            decode_profile,
            median_verified_kib_s: 0,
            notes,
        })
    }
}

/// Formats `format` as the schema's `"WIDTHxHEIGHT@FPS"` string (`docs/04` §16 example:
/// `"1280x720@30"`).
fn format_label(format: CameraFormat) -> String {
    format!(
        "{}x{}@{}",
        format.width, format.height, format.frames_per_second
    )
}

/// Reads frames from `stream` until `max_frames` have arrived or `window` has elapsed, returning
/// how many arrived and the most recently observed one. [`CameraError::Timeout`] is treated as
/// "no frame yet" and retried until the window elapses, matching the capture-loop convention
/// (`docs/04` §6); any other error aborts immediately.
async fn collect_readiness_frames(
    stream: &mut dyn CameraStream,
    window: Duration,
    max_frames: u32,
) -> Result<(u32, Option<CapturedFrame>), CameraError> {
    let start = Instant::now();
    let mut count = 0u32;
    let mut last_frame = None;
    while count < max_frames && start.elapsed() < window {
        match stream.next_frame().await {
            Ok(frame) => {
                count += 1;
                last_frame = Some(frame);
            }
            Err(CameraError::Timeout) => {}
            Err(err) => return Err(err),
        }
    }
    Ok((count, last_frame))
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{CameraCompatibilityRecord, format_label};
    use crate::CameraFormat;

    #[test]
    fn format_label_matches_the_docs_04_16_example() {
        let format = CameraFormat {
            width: 1280,
            height: 720,
            frames_per_second: 30,
        };
        assert_eq!(format_label(format), "1280x720@30");
    }

    #[test]
    fn record_round_trips_through_json_with_the_documented_field_names() {
        let record = CameraCompatibilityRecord {
            vendor_model: "Example Camera".to_owned(),
            os_build: "10.0.26200".to_owned(),
            backend: "nokhwa-msmf".to_owned(),
            driver: "unknown".to_owned(),
            formats_tested: vec!["1280x720@30".to_owned()],
            selected_format: "1280x720@30".to_owned(),
            release_reopen_ok: true,
            decode_profile: "qr-safe-03".to_owned(),
            median_verified_kib_s: 0,
            notes: String::new(),
        };
        let json = serde_json::to_value(&record).expect("record should serialize");
        for field in [
            "vendor_model",
            "os_build",
            "backend",
            "driver",
            "formats_tested",
            "selected_format",
            "release_reopen_ok",
            "decode_profile",
            "median_verified_kib_s",
            "notes",
        ] {
            assert!(
                json.get(field).is_some(),
                "expected JSON field {field} per docs/04 §16"
            );
        }
        let round_tripped: CameraCompatibilityRecord =
            serde_json::from_value(json).expect("record should deserialize back");
        assert_eq!(round_tripped, record);
    }
}

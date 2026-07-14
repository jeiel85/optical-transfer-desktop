//! Nokhwa-backed [`crate::CameraBackend`]/[`crate::CameraStream`] adapter.
//!
//! `docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §3.2: "Use Nokhwa with native input features for the
//! first implementation... keep all Nokhwa types inside `otx-camera`".
//!
//! `nokhwa::Camera` is a synchronous, blocking API; this module bridges it onto the
//! `async_trait` [`crate::CameraBackend`]/[`crate::CameraStream`] contract with
//! `tokio::task::spawn_blocking`, matching `docs/04` §6 ("the capture thread owns the stream; no
//! other thread calls camera APIs").
//!
//! Local verification status: this module compiles and lints cleanly against the real `nokhwa`
//! crate, its pure format-selection logic ([`select_format`]) is covered by unit tests using
//! synthetic capability lists, and — this sandbox turned out to expose a real Windows camera —
//! `enumerate`/`open`/`next_frame`/`close` were additionally exercised end-to-end against actual
//! hardware through `tools/camera-probe` (`camera-probe list` enumerated a physical "Integrated
//! Camera"; `camera-probe probe` opened it, negotiated 640x480@30 YUYV, and captured real frames
//! of the expected byte size). What remains genuinely unverified here is the two-laptop exit gate
//! in `docs/08_IMPLEMENTATION_GOALS.md` Goal 2, which needs a second physical device and display.

use std::time::Instant;

use nokhwa::utils::{
    ApiBackend, CameraIndex, CameraInfo, ControlValueSetter, FrameFormat, KnownCameraControl,
    RequestedFormat, RequestedFormatType, Resolution,
};
use nokhwa::{Camera, NokhwaError};

use crate::{
    CameraBackend, CameraBackendId, CameraControl, CameraDescriptor, CameraError, CameraFormat,
    CameraId, CameraOpenRequest, CameraStream, CapturedFrame, ControlResult, PixelFormat,
    StableIdQuality,
};

/// Identifies this adapter in [`CameraDescriptor::backend`].
const BACKEND_NAME: &str = "nokhwa-msmf";

/// Pixel-format preference order (`docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §7.1).
const PIXEL_FORMAT_PRIORITY: [FrameFormat; 6] = [
    FrameFormat::GRAY,
    FrameFormat::YUYV,
    FrameFormat::NV12,
    FrameFormat::MJPEG,
    FrameFormat::RAWRGB,
    FrameFormat::RAWBGR,
];

/// Resolution/frame-rate candidate order (`docs/04` §5).
const RESOLUTION_CANDIDATES: [(u32, u32, u32); 4] = [
    (1280, 720, 30),
    (1920, 1080, 30),
    (1280, 720, 15),
    (640, 480, 30),
];

/// [`CameraBackend`] implementation backed by the `nokhwa` crate's Windows Media Foundation input
/// (`docs/04` §3.2).
#[derive(Debug, Default)]
pub struct NokhwaCameraBackend;

impl NokhwaCameraBackend {
    /// Creates a new backend handle. Enumeration and opening query the OS at call time; this
    /// constructor performs no I/O.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

#[async_trait::async_trait]
impl CameraBackend for NokhwaCameraBackend {
    async fn enumerate(&self) -> Result<Vec<CameraDescriptor>, CameraError> {
        tokio::task::spawn_blocking(|| {
            nokhwa::query(ApiBackend::MediaFoundation)
                .map(|infos| infos.iter().map(descriptor_from_camera_info).collect())
                .map_err(|error| CameraError::EnumerationFailed(error.to_string()))
        })
        .await
        .map_err(|join_error| CameraError::BackendFailure(join_error.to_string()))?
    }

    async fn open(&self, request: CameraOpenRequest) -> Result<Box<dyn CameraStream>, CameraError> {
        tokio::task::spawn_blocking(move || open_blocking(&request))
            .await
            .map_err(|join_error| CameraError::BackendFailure(join_error.to_string()))?
    }
}

fn descriptor_from_camera_info(info: &CameraInfo) -> CameraDescriptor {
    let index = info.index().clone();
    let stable_id_quality = if index.is_string() {
        StableIdQuality::Stable
    } else {
        StableIdQuality::IndexOnly
    };
    CameraDescriptor {
        id: CameraId(index.as_string()),
        display_name: info.human_name(),
        backend: CameraBackendId(BACKEND_NAME.to_owned()),
        is_virtual: false,
        stable_id_quality,
    }
}

fn camera_index_from_id(id: &CameraId) -> CameraIndex {
    id.0.parse::<u32>()
        .map_or_else(|_| CameraIndex::String(id.0.clone()), CameraIndex::Index)
}

fn open_blocking(request: &CameraOpenRequest) -> Result<Box<dyn CameraStream>, CameraError> {
    let index = camera_index_from_id(&request.camera_id);
    let mut camera = Camera::with_backend(
        index,
        RequestedFormat::with_formats(RequestedFormatType::None, &PIXEL_FORMAT_PRIORITY),
        ApiBackend::MediaFoundation,
    )
    .map_err(|error| open_error_to_camera_error(&error, &request.camera_id))?;

    let compatible = camera
        .compatible_camera_formats()
        .map_err(|error| nokhwa_error_to_camera_error(&error))?;
    let chosen = select_format(&compatible, request.requested_format)
        .ok_or(CameraError::FormatNotSupported)?;
    camera
        .set_camera_requset(RequestedFormat::with_formats(
            RequestedFormatType::Exact(chosen),
            &PIXEL_FORMAT_PRIORITY,
        ))
        .map_err(|error| nokhwa_error_to_camera_error(&error))?;
    camera
        .open_stream()
        .map_err(|error| nokhwa_error_to_camera_error(&error))?;

    let active_format = CameraFormat {
        width: chosen.resolution().width(),
        height: chosen.resolution().height(),
        frames_per_second: u16::try_from(chosen.frame_rate()).unwrap_or(u16::MAX),
    };

    Ok(Box::new(NokhwaCameraStream {
        camera: Some(camera),
        active_format,
    }))
}

/// Picks a capture format from `available`, following the pixel-format preference
/// (`docs/04` §7.1) and the resolution/frame-rate candidate order (`docs/04` §5); within the
/// highest-priority pixel format that has any entries, falls back to the closest match to
/// `requested` if none of the candidate resolutions are present exactly.
fn select_format(
    available: &[nokhwa::utils::CameraFormat],
    requested: CameraFormat,
) -> Option<nokhwa::utils::CameraFormat> {
    for pixel_format in PIXEL_FORMAT_PRIORITY {
        let tier: Vec<nokhwa::utils::CameraFormat> = available
            .iter()
            .copied()
            .filter(|format| format.format() == pixel_format)
            .collect();
        if tier.is_empty() {
            continue;
        }
        for (width, height, fps) in RESOLUTION_CANDIDATES {
            if let Some(exact) = tier.iter().find(|format| {
                format.resolution() == Resolution::new(width, height) && format.frame_rate() == fps
            }) {
                return Some(*exact);
            }
        }
        return tier.into_iter().min_by_key(|format| {
            resolution_distance(format.resolution(), requested.width, requested.height)
                + fps_distance(format.frame_rate(), requested.frames_per_second)
        });
    }
    None
}

fn resolution_distance(actual: Resolution, width: u32, height: u32) -> u64 {
    let dx = i64::from(actual.width()) - i64::from(width);
    let dy = i64::from(actual.height()) - i64::from(height);
    dx.unsigned_abs().pow(2) + dy.unsigned_abs().pow(2)
}

fn fps_distance(actual: u32, requested: u16) -> u64 {
    u64::from(actual).abs_diff(u64::from(requested))
}

const fn frame_format_to_pixel_format(format: FrameFormat) -> PixelFormat {
    match format {
        FrameFormat::GRAY => PixelFormat::Grayscale,
        FrameFormat::YUYV => PixelFormat::Yuyv,
        FrameFormat::NV12 => PixelFormat::Nv12,
        FrameFormat::MJPEG => PixelFormat::Mjpeg,
        FrameFormat::RAWRGB => PixelFormat::Rgb,
        FrameFormat::RAWBGR => PixelFormat::Bgr,
    }
}

/// Best-effort row stride for a raw (non-compressed) frame format. `NV12` and `MJPEG` are not
/// fixed-stride formats; the packed width is reported as a best-effort hint only.
const fn stride_for(format: FrameFormat, width: u32) -> u32 {
    match format {
        FrameFormat::GRAY | FrameFormat::NV12 | FrameFormat::MJPEG => width,
        FrameFormat::YUYV => width * 2,
        FrameFormat::RAWRGB | FrameFormat::RAWBGR => width * 3,
    }
}

fn nokhwa_error_to_camera_error(error: &NokhwaError) -> CameraError {
    CameraError::BackendFailure(error.to_string())
}

fn open_error_to_camera_error(error: &NokhwaError, camera_id: &CameraId) -> CameraError {
    if matches!(error, NokhwaError::OpenDeviceError(..)) {
        CameraError::DeviceNotFound(camera_id.clone())
    } else {
        nokhwa_error_to_camera_error(error)
    }
}

/// [`CameraStream`] implementation wrapping an opened `nokhwa::Camera`. The camera is held as
/// `Option` so a call can temporarily move it onto a blocking task and hand it back afterward.
struct NokhwaCameraStream {
    camera: Option<Camera>,
    active_format: CameraFormat,
}

fn apply_control(
    camera: &mut Camera,
    control: CameraControl,
) -> Result<ControlResult, CameraError> {
    let (known, setter) = match control {
        CameraControl::SetAutoFocus(enabled) => (
            KnownCameraControl::Focus,
            ControlValueSetter::Boolean(enabled),
        ),
        CameraControl::SetExposureCompensation(value) => (
            KnownCameraControl::Exposure,
            ControlValueSetter::Integer(i64::from(value)),
        ),
        CameraControl::SetBrightness(value) => (
            KnownCameraControl::Brightness,
            ControlValueSetter::Integer(i64::from(value)),
        ),
    };
    match camera.set_camera_control(known, setter) {
        Ok(()) => Ok(ControlResult::Applied),
        Err(
            NokhwaError::UnsupportedOperationError(_)
            | NokhwaError::SetPropertyError { .. }
            | NokhwaError::GetPropertyError { .. },
        ) => Ok(ControlResult::Unsupported),
        Err(other) => Err(nokhwa_error_to_camera_error(&other)),
    }
}

#[async_trait::async_trait]
impl CameraStream for NokhwaCameraStream {
    fn active_format(&self) -> CameraFormat {
        self.active_format
    }

    async fn next_frame(&mut self) -> Result<CapturedFrame, CameraError> {
        let camera = self.camera.take().ok_or(CameraError::DeviceDisconnected)?;
        let active_format = self.active_format;
        let (camera, frame_result) = tokio::task::spawn_blocking(move || {
            let mut camera = camera;
            let frame_result = camera.frame();
            (camera, frame_result)
        })
        .await
        .map_err(|join_error| CameraError::BackendFailure(join_error.to_string()))?;
        self.camera = Some(camera);

        let buffer = frame_result.map_err(|error| nokhwa_error_to_camera_error(&error))?;
        let source_format = buffer.source_frame_format();
        // `nokhwa::Buffer::capture_timestamp` is a backend-relative `Duration`, not a
        // `std::time::Instant` (which has no public constructor from an arbitrary duration), so
        // the receipt time here is used as the monotonic capture timestamp approximation.
        Ok(CapturedFrame {
            format: active_format,
            pixel_format: frame_format_to_pixel_format(source_format),
            stride: stride_for(source_format, buffer.resolution().width()),
            captured_at: Instant::now(),
            pixels: buffer.buffer().to_vec(),
        })
    }

    async fn set_control(&mut self, control: CameraControl) -> Result<ControlResult, CameraError> {
        let mut camera = self.camera.take().ok_or(CameraError::DeviceDisconnected)?;
        let (camera, outcome) = tokio::task::spawn_blocking(move || {
            let outcome = apply_control(&mut camera, control);
            (camera, outcome)
        })
        .await
        .map_err(|join_error| CameraError::BackendFailure(join_error.to_string()))?;
        self.camera = Some(camera);
        outcome
    }

    async fn close(mut self: Box<Self>) -> Result<(), CameraError> {
        let Some(mut camera) = self.camera.take() else {
            return Ok(());
        };
        tokio::task::spawn_blocking(move || camera.stop_stream())
            .await
            .map_err(|join_error| CameraError::BackendFailure(join_error.to_string()))?
            .map_err(|error| nokhwa_error_to_camera_error(&error))
    }
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use nokhwa::utils::{
        CameraFormat as NokhwaCameraFormat, CameraIndex, CameraInfo, FrameFormat, Resolution,
    };

    use super::{descriptor_from_camera_info, select_format};
    use crate::{CameraFormat, StableIdQuality};

    fn fmt(format: FrameFormat, width: u32, height: u32, fps: u32) -> NokhwaCameraFormat {
        NokhwaCameraFormat::new(Resolution::new(width, height), format, fps)
    }

    #[test]
    fn prefers_the_highest_priority_pixel_format_with_an_exact_candidate_match() {
        let available = vec![
            fmt(FrameFormat::RAWRGB, 1280, 720, 30),
            fmt(FrameFormat::GRAY, 1280, 720, 30),
        ];
        let requested = CameraFormat {
            width: 1280,
            height: 720,
            frames_per_second: 30,
        };
        let chosen = select_format(&available, requested).expect("a format should be selected");
        assert_eq!(chosen.format(), FrameFormat::GRAY);
    }

    #[test]
    fn stays_within_the_preferred_tier_even_without_an_exact_candidate_match() {
        // GRAY only offers an unlisted resolution; RAWRGB offers an exact candidate match.
        // The pixel-format tier should still win over chasing an exact resolution in a
        // lower-priority tier.
        let available = vec![
            fmt(FrameFormat::GRAY, 800, 600, 24),
            fmt(FrameFormat::RAWRGB, 1280, 720, 30),
        ];
        let requested = CameraFormat {
            width: 1280,
            height: 720,
            frames_per_second: 30,
        };
        let chosen = select_format(&available, requested).expect("a format should be selected");
        assert_eq!(chosen.format(), FrameFormat::GRAY);
        assert_eq!(chosen.resolution(), Resolution::new(800, 600));
    }

    #[test]
    fn falls_back_to_the_closest_resolution_within_the_chosen_tier() {
        let available = vec![
            fmt(FrameFormat::GRAY, 640, 480, 30),
            fmt(FrameFormat::GRAY, 320, 240, 30),
        ];
        let requested = CameraFormat {
            width: 600,
            height: 450,
            frames_per_second: 30,
        };
        let chosen = select_format(&available, requested).expect("a format should be selected");
        assert_eq!(chosen.resolution(), Resolution::new(640, 480));
    }

    #[test]
    fn no_available_formats_selects_nothing() {
        assert!(
            select_format(
                &[],
                CameraFormat {
                    width: 1280,
                    height: 720,
                    frames_per_second: 30
                }
            )
            .is_none()
        );
    }

    #[test]
    fn descriptor_reports_index_only_quality_for_numeric_indices() {
        let info = CameraInfo::new("Example Camera", "", "", CameraIndex::Index(0));
        let descriptor = descriptor_from_camera_info(&info);
        assert_eq!(descriptor.stable_id_quality, StableIdQuality::IndexOnly);
        assert_eq!(descriptor.id.0, "0");
    }

    #[test]
    fn descriptor_reports_stable_quality_for_string_indices() {
        let info = CameraInfo::new(
            "Example Camera",
            "",
            "",
            CameraIndex::String("usb#vid_1234&pid_5678".to_owned()),
        );
        let descriptor = descriptor_from_camera_info(&info);
        assert_eq!(descriptor.stable_id_quality, StableIdQuality::Stable);
    }
}

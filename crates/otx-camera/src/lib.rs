#![forbid(unsafe_code)]

//! Camera abstraction boundary (`docs/02_SYSTEM_ARCHITECTURE.md` §2.7,
//! `docs/15_API_CONTRACTS.md` §5, `docs/04_CAMERA_AND_OPTICAL_PIPELINE.md`).
//!
//! This crate follows the `docs/15_API_CONTRACTS.md` §5 contract (async, cancellation-aware
//! through owner task shutdown) rather than the earlier synchronous sketch in `docs/02` §2.7:
//! `docs/15` is the document that "fixes the first implementation boundary" between crates, it
//! carries strictly more detail (monotonic timestamps, `CameraDescriptor`, cancellation
//! semantics), and the workspace already pins `async-trait`/`tokio` as dependencies for this
//! purpose specifically.
//!
//! Local verification status: this crate's traits, types, and [`pipeline`] logic are exercised by
//! synthetic in-memory frames and pass `cargo test` in this sandbox. The Nokhwa-backed
//! [`nokhwa_backend`] adapter compiles and lints cleanly against the real `nokhwa` crate; see its
//! module doc for a further, unexpected finding: this sandbox exposes a real Windows camera, so
//! `enumerate`/`open`/`next_frame`/`close` were additionally verified end-to-end against actual
//! hardware via `tools/camera-probe`. The two-laptop exit gate in
//! `docs/08_IMPLEMENTATION_GOALS.md` Goal 2 still needs a second physical device/display and
//! remains unverified here.

pub mod compatibility;
pub mod nokhwa_backend;
pub mod pipeline;

use std::time::Instant;

/// Stable application-level camera identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CameraId(pub String);

/// Identifies which backend produced a [`CameraDescriptor`] (`docs/04` §3.3: a fallback adapter
/// coexists with the primary backend without changing session or protocol APIs).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CameraBackendId(pub String);

/// Confidence that a [`CameraId`] survives reboot or replug (`docs/04` §4: "device indexes alone
/// are not persisted unless no stable identifier exists").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StableIdQuality {
    /// The identifier is expected to remain stable across reboot and replug (for example, a
    /// hardware serial number).
    Stable,
    /// No stable identifier was available; the identifier is only a positional index.
    IndexOnly,
}

/// One enumerated camera device (`docs/04` §4: physical and virtual devices must be visibly
/// distinguished).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraDescriptor {
    /// Application-level identifier for this device.
    pub id: CameraId,
    /// Human-readable label for device-selection UI.
    pub display_name: String,
    /// Which backend enumerated this device.
    pub backend: CameraBackendId,
    /// Whether this device is a virtual/software camera rather than physical hardware.
    pub is_virtual: bool,
    /// Confidence that `id` will still refer to the same device after reboot or replug.
    pub stable_id_quality: StableIdQuality,
}

/// A requested or actual capture format (`docs/04` §5 format negotiation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameraFormat {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Capture rate in frames per second.
    pub frames_per_second: u16,
}

/// Pixel layout of a captured frame's bytes (`docs/04` §7.1 preferred input formats, in
/// descending preference order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    /// Single-channel luminance, natively provided by the device.
    Grayscale,
    /// YUYV 4:2:2 packed luma/chroma.
    Yuyv,
    /// NV12 planar luma with interleaved chroma.
    Nv12,
    /// MJPEG-compressed frame, one JPEG image per frame.
    Mjpeg,
    /// Interleaved 8-bit red/green/blue.
    Rgb,
    /// Interleaved 8-bit blue/green/red.
    Bgr,
}

/// A request to open a camera at, or nearest to, a candidate format
/// (`docs/04` §5 negotiation order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraOpenRequest {
    /// Which enumerated device to open.
    pub camera_id: CameraId,
    /// The first format to attempt; the backend records what it actually negotiated.
    pub requested_format: CameraFormat,
}

/// One captured frame (`docs/15_API_CONTRACTS.md` §5: timestamps are monotonic capture
/// timestamps where available).
#[derive(Debug, Clone)]
pub struct CapturedFrame {
    /// The format this frame was actually captured at.
    pub format: CameraFormat,
    /// Pixel layout of `pixels`.
    pub pixel_format: PixelFormat,
    /// Bytes per row, which may exceed the format width for alignment.
    pub stride: u32,
    /// Monotonic capture timestamp, where the backend can provide one.
    pub captured_at: Instant,
    /// Row-major raw frame bytes in `pixel_format` layout.
    pub pixels: Vec<u8>,
}

/// A runtime camera control adjustment. Controls beyond focus/exposure/brightness are
/// backend-specific and may be rejected as [`ControlResult::Unsupported`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraControl {
    /// Enables or disables continuous autofocus.
    SetAutoFocus(bool),
    /// Sets exposure compensation in the backend's native step units.
    SetExposureCompensation(i32),
    /// Sets brightness in the backend's native step units.
    SetBrightness(i32),
}

/// Outcome of applying a [`CameraControl`] (`docs/15_API_CONTRACTS.md` §5: unsupported controls
/// resolve to `Unsupported`, not a generic failure).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlResult {
    /// The control was applied.
    Applied,
    /// The backend or device does not support this control.
    Unsupported,
}

/// Errors from a [`CameraBackend`] or [`CameraStream`] operation.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum CameraError {
    /// No frame arrived before the caller's deadline.
    #[error("no frame available before the deadline")]
    Timeout,
    /// The requested device is not present.
    #[error("camera {} was not found", (.0).0)]
    DeviceNotFound(CameraId),
    /// No candidate format could be negotiated with the device.
    #[error("no supported format could be negotiated")]
    FormatNotSupported,
    /// The device was disconnected while a stream was open.
    #[error("the camera device was disconnected")]
    DeviceDisconnected,
    /// The operating system denied camera access.
    #[error("camera access was denied by the operating system")]
    PermissionDenied,
    /// The device exists and access is permitted, but it is already held open by another
    /// process or application.
    #[error("the camera is in use by another application")]
    Busy,
    /// Enumerating devices failed.
    #[error("enumeration failed: {0}")]
    EnumerationFailed(String),
    /// An underlying backend failure not covered by a more specific variant.
    #[error("backend failure: {0}")]
    BackendFailure(String),
}

impl CameraError {
    /// Whether the capture loop should attempt to reopen the stream rather than give up
    /// (`docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §6 capture-loop pseudo-code). [`Self::Busy`] is
    /// deliberately excluded: another process holding the device will not release it just because
    /// this process retries the same reopen-with-backoff loop, so it is treated as a terminal
    /// error the caller must surface instead.
    #[must_use]
    pub const fn is_recoverable(&self) -> bool {
        matches!(self, Self::Timeout | Self::DeviceDisconnected)
    }

    /// A stable, machine-readable error code (`docs/04` §4: "enumeration errors map to stable
    /// error codes").
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Timeout => "CAMERA-TIMEOUT",
            Self::DeviceNotFound(_) => "CAMERA-NOT-FOUND",
            Self::FormatNotSupported => "CAMERA-FORMAT-UNSUPPORTED",
            Self::DeviceDisconnected => "CAMERA-DISCONNECTED",
            Self::PermissionDenied => "CAMERA-PERMISSION-DENIED",
            Self::Busy => "CAMERA-BUSY",
            Self::EnumerationFailed(_) => "CAMERA-ENUMERATION-FAILED",
            Self::BackendFailure(_) => "CAMERA-BACKEND-FAILURE",
        }
    }
}

/// Camera backend contract (`docs/15_API_CONTRACTS.md` §5).
#[async_trait::async_trait]
pub trait CameraBackend: Send + Sync {
    /// Lists currently available camera devices.
    ///
    /// # Errors
    /// Returns [`CameraError::EnumerationFailed`] if the underlying platform API fails.
    async fn enumerate(&self) -> Result<Vec<CameraDescriptor>, CameraError>;

    /// Opens a camera stream at, or nearest to, the requested format.
    ///
    /// # Errors
    /// Returns [`CameraError::DeviceNotFound`], [`CameraError::FormatNotSupported`], or
    /// [`CameraError::PermissionDenied`].
    async fn open(&self, request: CameraOpenRequest) -> Result<Box<dyn CameraStream>, CameraError>;
}

/// An open camera capture stream (`docs/15_API_CONTRACTS.md` §5). The capture thread/task owns
/// the stream; no other caller invokes camera APIs concurrently
/// (`docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §6).
#[async_trait::async_trait]
pub trait CameraStream: Send {
    /// The format actually negotiated when the stream was opened
    /// (`docs/04` §5: "record the actual width, height, frame rate, and pixel format").
    fn active_format(&self) -> CameraFormat;

    /// Waits for the next captured frame.
    ///
    /// # Errors
    /// Returns [`CameraError::Timeout`] or a fatal [`CameraError`].
    async fn next_frame(&mut self) -> Result<CapturedFrame, CameraError>;

    /// Applies a runtime control.
    ///
    /// # Errors
    /// Returns a [`CameraError`] other than for an unsupported control, which resolves as
    /// `Ok(ControlResult::Unsupported)`.
    async fn set_control(&mut self, control: CameraControl) -> Result<ControlResult, CameraError>;

    /// Closes the stream and releases the device.
    ///
    /// # Errors
    /// Returns a [`CameraError`] if releasing the device failed.
    async fn close(self: Box<Self>) -> Result<(), CameraError>;
}

/// Diagnostic release/reopen preflight (`docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §10 Phase 1:
/// "verify the camera can be released and reopened in a diagnostic preflight test when
/// requested").
///
/// Opens `request` once, closes that stream, then reopens the same `request` and closes it
/// again, reporting whether both the release and the reopen succeeded.
///
/// `Err` vs. `Ok(false)`: this function returns `Err` only when the *baseline* open fails,
/// because at that point nothing about release/reopen behavior could be evaluated at all — that
/// is a different diagnostic (the device could not be opened in the first place), not the one
/// this preflight exists to answer. Once a baseline stream is open, a failure to close it or to
/// reopen it afterward *is* the outcome this preflight measures, so those failures resolve to
/// `Ok(false)` rather than propagating as an error.
///
/// # Errors
/// Returns a [`CameraError`] if the initial baseline `open` fails.
pub async fn release_reopen_preflight(
    backend: &dyn CameraBackend,
    request: CameraOpenRequest,
) -> Result<bool, CameraError> {
    let baseline = backend.open(request.clone()).await?;
    if baseline.close().await.is_err() {
        return Ok(false);
    }

    let Ok(reopened) = backend.open(request).await else {
        return Ok(false);
    };
    Ok(reopened.close().await.is_ok())
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::time::Instant;

    use super::{
        CameraBackend, CameraControl, CameraDescriptor, CameraError, CameraFormat, CameraId,
        CameraOpenRequest, CameraStream, CapturedFrame, ControlResult, PixelFormat,
        release_reopen_preflight,
    };
    use crate::pipeline::{DEFAULT_NEAR_BLACK_LUMINANCE_THRESHOLD, is_near_black};

    #[test]
    fn timeout_and_disconnect_are_recoverable() {
        assert!(CameraError::Timeout.is_recoverable());
        assert!(CameraError::DeviceDisconnected.is_recoverable());
    }

    #[test]
    fn not_found_and_permission_denied_are_not_recoverable() {
        assert!(!CameraError::DeviceNotFound(CameraId("cam-0".to_owned())).is_recoverable());
        assert!(!CameraError::PermissionDenied.is_recoverable());
        assert!(!CameraError::FormatNotSupported.is_recoverable());
    }

    #[test]
    fn busy_is_not_recoverable() {
        assert!(!CameraError::Busy.is_recoverable());
    }

    #[test]
    fn every_variant_has_a_distinct_stable_code() {
        let variants = [
            CameraError::Timeout,
            CameraError::DeviceNotFound(CameraId("cam-0".to_owned())),
            CameraError::FormatNotSupported,
            CameraError::DeviceDisconnected,
            CameraError::PermissionDenied,
            CameraError::Busy,
            CameraError::EnumerationFailed("x".to_owned()),
            CameraError::BackendFailure("y".to_owned()),
        ];
        let codes: Vec<&'static str> = variants.iter().map(CameraError::code).collect();
        let mut deduped = codes.clone();
        deduped.sort_unstable();
        deduped.dedup();
        assert_eq!(
            codes.len(),
            deduped.len(),
            "expected every CameraError variant to have a unique code"
        );
    }

    // --- Mock CameraBackend/CameraStream test double (Goal 8: "test camera busy, privacy
    // shutter, permission denial, hot unplug, and reopen") ---

    /// One scripted `MockCameraStream`: a queue of `next_frame` outcomes plus the outcome of
    /// closing the stream.
    struct ScriptedStream {
        frames: VecDeque<Result<CapturedFrame, CameraError>>,
        close_result: Result<(), CameraError>,
        format: CameraFormat,
    }

    struct MockCameraStream {
        frames: VecDeque<Result<CapturedFrame, CameraError>>,
        close_result: Result<(), CameraError>,
        format: CameraFormat,
    }

    #[async_trait::async_trait]
    impl CameraStream for MockCameraStream {
        fn active_format(&self) -> CameraFormat {
            self.format
        }

        async fn next_frame(&mut self) -> Result<CapturedFrame, CameraError> {
            self.frames
                .pop_front()
                .unwrap_or_else(|| Err(CameraError::Timeout))
        }

        async fn set_control(
            &mut self,
            _control: CameraControl,
        ) -> Result<ControlResult, CameraError> {
            Ok(ControlResult::Unsupported)
        }

        async fn close(self: Box<Self>) -> Result<(), CameraError> {
            self.close_result
        }
    }

    /// Scriptable [`CameraBackend`] double: `open` calls consume, in order, the results supplied
    /// to [`MockCameraBackend::new`].
    struct MockCameraBackend {
        opens: Mutex<VecDeque<Result<ScriptedStream, CameraError>>>,
    }

    impl MockCameraBackend {
        fn new(opens: Vec<Result<ScriptedStream, CameraError>>) -> Self {
            Self {
                opens: Mutex::new(opens.into_iter().collect()),
            }
        }
    }

    #[async_trait::async_trait]
    impl CameraBackend for MockCameraBackend {
        async fn enumerate(&self) -> Result<Vec<CameraDescriptor>, CameraError> {
            Ok(Vec::new())
        }

        async fn open(
            &self,
            _request: CameraOpenRequest,
        ) -> Result<Box<dyn CameraStream>, CameraError> {
            let popped = {
                let mut opens = self.opens.lock().expect("mock backend mutex not poisoned");
                opens.pop_front()
            };
            let scripted = popped.unwrap_or_else(|| {
                Err(CameraError::BackendFailure(
                    "mock open script exhausted".to_owned(),
                ))
            });
            scripted.map(|stream| {
                Box::new(MockCameraStream {
                    frames: stream.frames,
                    close_result: stream.close_result,
                    format: stream.format,
                }) as Box<dyn CameraStream>
            })
        }
    }

    fn mock_format() -> CameraFormat {
        CameraFormat {
            width: 4,
            height: 4,
            frames_per_second: 30,
        }
    }

    fn mock_request() -> CameraOpenRequest {
        CameraOpenRequest {
            camera_id: CameraId("mock-cam".to_owned()),
            requested_format: mock_format(),
        }
    }

    fn synthetic_grayscale_frame(byte: u8) -> CapturedFrame {
        CapturedFrame {
            format: mock_format(),
            pixel_format: PixelFormat::Grayscale,
            stride: 4,
            captured_at: Instant::now(),
            pixels: vec![byte; 16],
        }
    }

    fn healthy_stream_script() -> ScriptedStream {
        ScriptedStream {
            frames: VecDeque::new(),
            close_result: Ok(()),
            format: mock_format(),
        }
    }

    #[tokio::test]
    async fn busy_open_fails_the_preflight_without_pretending_success() {
        let backend = MockCameraBackend::new(vec![Err(CameraError::Busy)]);
        let result = release_reopen_preflight(&backend, mock_request()).await;
        assert_eq!(result, Err(CameraError::Busy));
        assert!(!CameraError::Busy.is_recoverable());
    }

    #[tokio::test]
    async fn permission_denied_open_fails_the_preflight() {
        let backend = MockCameraBackend::new(vec![Err(CameraError::PermissionDenied)]);
        let result = release_reopen_preflight(&backend, mock_request()).await;
        assert_eq!(result, Err(CameraError::PermissionDenied));
        assert!(!CameraError::PermissionDenied.is_recoverable());
    }

    #[tokio::test]
    async fn successful_release_reopen_preflight_reports_true() {
        let backend = MockCameraBackend::new(vec![
            Ok(healthy_stream_script()),
            Ok(healthy_stream_script()),
        ]);
        let result = release_reopen_preflight(&backend, mock_request()).await;
        assert_eq!(result, Ok(true));
    }

    #[tokio::test]
    async fn hot_unplug_then_replug_recovers_and_frames_pass_the_near_black_check() {
        // Four scripted opens: (1) the initial session stream, which yields one good bright
        // frame and then disconnects mid-stream; (2) the reopen after the simulated
        // unplug/replug, which yields a good bright frame; (3)-(4) a full
        // `release_reopen_preflight` run afterward, confirming the device is healthy again.
        let backend = MockCameraBackend::new(vec![
            Ok(ScriptedStream {
                frames: VecDeque::from(vec![
                    Ok(synthetic_grayscale_frame(220)),
                    Err(CameraError::DeviceDisconnected),
                ]),
                close_result: Ok(()),
                format: mock_format(),
            }),
            Ok(ScriptedStream {
                frames: VecDeque::from(vec![Ok(synthetic_grayscale_frame(210))]),
                close_result: Ok(()),
                format: mock_format(),
            }),
            Ok(healthy_stream_script()),
            Ok(healthy_stream_script()),
        ]);

        let mut stream = backend
            .open(mock_request())
            .await
            .expect("initial open should succeed");

        let first_frame = stream
            .next_frame()
            .await
            .expect("first frame should arrive before the simulated unplug");
        assert_eq!(
            is_near_black(&first_frame, DEFAULT_NEAR_BLACK_LUMINANCE_THRESHOLD),
            Some(false),
            "a bright synthetic frame should not be reported as near-black"
        );

        let disconnect_err = stream
            .next_frame()
            .await
            .expect_err("second next_frame should report the simulated unplug");
        assert_eq!(disconnect_err, CameraError::DeviceDisconnected);
        assert!(
            disconnect_err.is_recoverable(),
            "docs/04 §6: DeviceDisconnected should trigger reopen_with_backoff, not a fatal exit"
        );

        // Simulate the capture loop's reopen-with-backoff after the disconnect (docs/04 §6).
        let mut replugged_stream = backend
            .open(mock_request())
            .await
            .expect("reopen after simulated replug should succeed");
        let replug_frame = replugged_stream
            .next_frame()
            .await
            .expect("a frame should arrive again after replugging");
        assert_eq!(
            is_near_black(&replug_frame, DEFAULT_NEAR_BLACK_LUMINANCE_THRESHOLD),
            Some(false)
        );
        replugged_stream
            .close()
            .await
            .expect("closing the replugged stream should succeed");

        // The device should now also pass a full release/reopen preflight.
        let preflight_result = release_reopen_preflight(&backend, mock_request()).await;
        assert_eq!(preflight_result, Ok(true));
    }
}

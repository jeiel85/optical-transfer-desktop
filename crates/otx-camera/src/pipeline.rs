//! Capture pipeline: a bounded drop-oldest frame queue, a region-of-interest tracking state
//! machine, and a small decode worker pool
//! (`docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §6-7).
//!
//! Camera I/O and QR decoding are deliberately kept out of this module so it can be exercised
//! with synthetic frames without real camera hardware
//! (`docs/08_IMPLEMENTATION_GOALS.md` Goal 2: "implement capture, bounded queues, grayscale/ROI
//! pipeline, two decode workers").

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::{CapturedFrame, PixelFormat};

/// A captured frame paired with the instant it was queued
/// (`docs/04` §6: `TimestampedFrame::new(frame)`).
#[derive(Debug, Clone)]
pub struct TimestampedFrame {
    /// The captured frame.
    pub frame: CapturedFrame,
    /// When this frame was pushed into a [`CaptureQueue`].
    pub queued_at: Instant,
}

impl TimestampedFrame {
    /// Wraps `frame`, stamping it with the current instant.
    #[must_use]
    pub fn new(frame: CapturedFrame) -> Self {
        Self {
            queued_at: Instant::now(),
            frame,
        }
    }
}

/// A bounded frame queue that drops the oldest queued frame once full
/// (`docs/04` §6: `raw_queue.push_drop_oldest`; Goal 2 exit gate: "stale capture queue never
/// exceeds configured bound").
#[derive(Debug)]
pub struct CaptureQueue {
    capacity: usize,
    frames: VecDeque<TimestampedFrame>,
    dropped_count: u64,
}

impl CaptureQueue {
    /// Creates an empty queue holding at most `capacity` frames.
    ///
    /// # Panics
    /// Panics if `capacity` is zero.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        assert!(capacity > 0, "capture queue capacity must be nonzero");
        Self {
            capacity,
            frames: VecDeque::with_capacity(capacity),
            dropped_count: 0,
        }
    }

    /// Pushes `frame`, first dropping the oldest queued frame if already at capacity.
    pub fn push_drop_oldest(&mut self, frame: TimestampedFrame) {
        if self.frames.len() >= self.capacity {
            self.frames.pop_front();
            self.dropped_count += 1;
        }
        self.frames.push_back(frame);
    }

    /// Removes and returns the oldest queued frame, if any.
    pub fn pop(&mut self) -> Option<TimestampedFrame> {
        self.frames.pop_front()
    }

    /// Number of frames currently queued.
    #[must_use]
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Whether the queue currently holds no frames.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// The configured maximum number of queued frames.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// Total number of frames dropped over this queue's lifetime because it was full.
    #[must_use]
    pub const fn dropped_count(&self) -> u64 {
        self.dropped_count
    }
}

/// Region-of-interest tracking state (`docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackingState {
    /// The last decode confidently located the opposite display's QR region.
    Locked,
    /// Tracking has degraded after one failed decode; not yet considered lost.
    Weak,
    /// Tracking has been lost for less than the long-lost threshold (`docs/04` §7.2: "lost <
    /// 2 s").
    LostRecent,
    /// Tracking has been lost for at least the long-lost threshold (`docs/04` §7.2: "lost ≥
    /// 2 s").
    LostLong,
}

/// Which region a decode worker should attempt next
/// (`docs/04` §7.2 decode-schedule table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeTarget {
    /// The last confidently decoded QR quadrilateral, expanded by a configurable margin.
    TrackedRoi,
    /// A larger region around the tracked ROI, used while tracking is weak.
    ExpandedRoi,
    /// The expected opposite-screen area configured during calibration.
    SearchRoi,
    /// The entire captured frame.
    FullFrame,
}

/// A rectangular region of interest in pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Roi {
    /// Left edge, in pixels.
    pub x: u32,
    /// Top edge, in pixels.
    pub y: u32,
    /// Width, in pixels.
    pub width: u32,
    /// Height, in pixels.
    pub height: u32,
}

/// Tracks the opposite display's QR region across frames and decides the decode schedule
/// (`docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §7.2).
#[derive(Debug, Clone)]
pub struct RoiTracker {
    state: TrackingState,
    tracked_roi: Option<Roi>,
    search_roi: Roi,
    lost_since: Option<Instant>,
    long_lost_threshold: Duration,
    poll_count: u64,
}

impl RoiTracker {
    /// Creates a tracker with no locked region yet, starting in [`TrackingState::LostRecent`] as
    /// of `now`.
    #[must_use]
    pub const fn new(search_roi: Roi, now: Instant) -> Self {
        Self {
            state: TrackingState::LostRecent,
            tracked_roi: None,
            search_roi,
            lost_since: Some(now),
            long_lost_threshold: Duration::from_secs(2),
            poll_count: 0,
        }
    }

    /// The current tracking state.
    #[must_use]
    pub const fn state(&self) -> TrackingState {
        self.state
    }

    /// The last confidently decoded region, if any.
    #[must_use]
    pub const fn tracked_roi(&self) -> Option<Roi> {
        self.tracked_roi
    }

    /// The configured calibration search region.
    #[must_use]
    pub const fn search_roi(&self) -> Roi {
        self.search_roi
    }

    /// Records a confident decode of `roi`, transitioning to [`TrackingState::Locked`].
    pub const fn on_decode_success(&mut self, roi: Roi) {
        self.tracked_roi = Some(roi);
        self.lost_since = None;
        self.state = TrackingState::Locked;
    }

    /// Records a failed decode attempt as of `now`, degrading tracking confidence.
    pub fn on_decode_failure(&mut self, now: Instant) {
        self.state = match self.state {
            TrackingState::Locked => TrackingState::Weak,
            TrackingState::Weak | TrackingState::LostRecent | TrackingState::LostLong => {
                let since = *self.lost_since.get_or_insert(now);
                if now.duration_since(since) >= self.long_lost_threshold {
                    TrackingState::LostLong
                } else {
                    TrackingState::LostRecent
                }
            }
        };
    }

    /// Chooses the next region to decode per the `docs/04` §7.2 schedule table, advancing
    /// internal alternation/periodic counters.
    pub const fn next_decode_target(&mut self) -> DecodeTarget {
        self.poll_count += 1;
        match self.state {
            TrackingState::Locked => DecodeTarget::TrackedRoi,
            TrackingState::Weak => {
                if self.poll_count.is_multiple_of(2) {
                    DecodeTarget::ExpandedRoi
                } else {
                    DecodeTarget::TrackedRoi
                }
            }
            TrackingState::LostRecent => DecodeTarget::SearchRoi,
            TrackingState::LostLong => {
                if self.poll_count.is_multiple_of(3) {
                    DecodeTarget::FullFrame
                } else {
                    DecodeTarget::SearchRoi
                }
            }
        }
    }
}

/// One unit of decode work: a queued frame and which region to attempt.
#[derive(Debug, Clone)]
pub struct DecodeJob {
    /// The frame to decode.
    pub frame: TimestampedFrame,
    /// Which region the worker should attempt.
    pub target: DecodeTarget,
}

/// Default mean-luminance threshold (0-255 scale) below which a frame is reported as near-black.
///
/// (`docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §10 Phase 1: "detect privacy shutter or near-black
/// image heuristically".) See [`is_near_black`]. Chosen well below typical ambient-lit sensor
/// noise floors so only a genuinely covered lens or engaged privacy shutter trips it.
pub const DEFAULT_NEAR_BLACK_LUMINANCE_THRESHOLD: f64 = 8.0;

/// Computes the mean luminance (0-255 scale) of `frame`'s already-captured pixel bytes, or `None`
/// if that cannot be determined cheaply.
///
/// `frame.pixel_format` selects how luminance samples are extracted from `frame.pixels`, using
/// `frame.stride` to skip any row padding beyond `frame.format.width` (`docs/04` §7.1: "avoid an
/// unnecessary full-resolution ... allocation" — this walks the raw bytes directly rather than
/// building an intermediate image):
///
/// - [`PixelFormat::Grayscale`] and [`PixelFormat::Nv12`]: each luma-plane byte is a sample
///   directly;
/// - [`PixelFormat::Yuyv`]: luma samples are the `Y` bytes at even offsets within each 4:2:2
///   macropixel pair;
/// - [`PixelFormat::Rgb`] and [`PixelFormat::Bgr`]: every channel byte is averaged in, which is
///   equivalent to averaging each pixel's channels and then averaging across pixels;
/// - [`PixelFormat::Mjpeg`]: `None`. MJPEG frames are compressed; a true luminance value would
///   require a full JPEG decode, and this heuristic deliberately stays a plain, dependency-free
///   function over raw bytes rather than pulling in an image decoder for it.
#[must_use]
pub fn mean_luminance(frame: &CapturedFrame) -> Option<f64> {
    let stride = usize_from_u32(frame.stride);
    let width = usize_from_u32(frame.format.width);
    let height = usize_from_u32(frame.format.height);
    match frame.pixel_format {
        PixelFormat::Grayscale | PixelFormat::Nv12 => {
            Some(mean_selected_bytes(&frame.pixels, stride, height, width, 1))
        }
        PixelFormat::Yuyv => Some(mean_selected_bytes(
            &frame.pixels,
            stride,
            height,
            width.saturating_mul(2),
            2,
        )),
        PixelFormat::Rgb | PixelFormat::Bgr => Some(mean_selected_bytes(
            &frame.pixels,
            stride,
            height,
            width.saturating_mul(3),
            1,
        )),
        PixelFormat::Mjpeg => None,
    }
}

/// Whether `frame` is near-black or privacy-shutter-covered, per `threshold`
/// (`docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §10 Phase 1).
///
/// `None` when [`mean_luminance`] cannot determine a value for `frame`'s pixel format.
#[must_use]
pub fn is_near_black(frame: &CapturedFrame, threshold: f64) -> Option<bool> {
    mean_luminance(frame).map(|luminance| luminance < threshold)
}

/// Sums every `step`-th byte of the first `valid_len` bytes of each of the first `height` rows
/// (each row being one `stride`-byte chunk of `pixels`), then divides by the sample count.
/// Never panics: a zero or oversized `stride`/`valid_len` simply yields fewer or zero samples
/// (reported as a mean of `0.0`) rather than indexing out of bounds.
fn mean_selected_bytes(
    pixels: &[u8],
    stride: usize,
    height: usize,
    valid_len: usize,
    step: usize,
) -> f64 {
    let mut sum: u64 = 0;
    let mut count: u64 = 0;
    for row in pixels.chunks(stride.max(1)).take(height) {
        let valid = row.get(..valid_len.min(row.len())).unwrap_or(row);
        for &byte in valid.iter().step_by(step.max(1)) {
            sum += u64::from(byte);
            count += 1;
        }
    }
    if count == 0 {
        0.0
    } else {
        as_f64(sum) / as_f64(count)
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "mean luminance is a coarse heuristic threshold comparison, not an exact accounting figure"
)]
const fn as_f64(value: u64) -> f64 {
    value as f64
}

fn usize_from_u32(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// Runs `worker_count` decode worker threads pulling jobs from `jobs` and sending results on the
/// returned channel (`docs/08_IMPLEMENTATION_GOALS.md` Goal 2: "...two decode workers").
///
/// `decode` must be safe to call concurrently from multiple worker threads. At least one worker
/// is always spawned.
pub fn spawn_decode_workers<T, F>(
    worker_count: usize,
    jobs: Receiver<DecodeJob>,
    decode: F,
) -> (Vec<JoinHandle<()>>, Receiver<T>)
where
    T: Send + 'static,
    F: Fn(DecodeJob) -> T + Send + Sync + 'static,
{
    let jobs = Arc::new(Mutex::new(jobs));
    let decode = Arc::new(decode);
    let (result_tx, result_rx): (Sender<T>, Receiver<T>) = mpsc::channel();

    let handles = (0..worker_count.max(1))
        .map(|_| {
            let jobs = Arc::clone(&jobs);
            let decode = Arc::clone(&decode);
            let result_tx = result_tx.clone();
            thread::spawn(move || {
                loop {
                    let next_job = {
                        let Ok(guard) = jobs.lock() else { break };
                        guard.recv()
                    };
                    let Ok(job) = next_job else { break };
                    if result_tx.send(decode(job)).is_err() {
                        break;
                    }
                }
            })
        })
        .collect();

    (handles, result_rx)
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::{
        CaptureQueue, DEFAULT_NEAR_BLACK_LUMINANCE_THRESHOLD, DecodeJob, DecodeTarget, Roi,
        RoiTracker, TimestampedFrame, TrackingState, is_near_black, mean_luminance,
        spawn_decode_workers,
    };
    use crate::{CameraFormat, CapturedFrame, PixelFormat};

    fn synthetic_frame(byte: u8) -> CapturedFrame {
        CapturedFrame {
            format: CameraFormat {
                width: 4,
                height: 4,
                frames_per_second: 30,
            },
            pixel_format: PixelFormat::Grayscale,
            stride: 4,
            captured_at: Instant::now(),
            pixels: vec![byte; 16],
        }
    }

    fn frame_with(pixel_format: PixelFormat, stride: u32, pixels: Vec<u8>) -> CapturedFrame {
        CapturedFrame {
            format: CameraFormat {
                width: 4,
                height: 2,
                frames_per_second: 30,
            },
            pixel_format,
            stride,
            captured_at: Instant::now(),
            pixels,
        }
    }

    #[test]
    fn all_zero_grayscale_bytes_are_near_black() {
        let frame = synthetic_frame(0);
        assert_eq!(mean_luminance(&frame), Some(0.0));
        assert_eq!(
            is_near_black(&frame, DEFAULT_NEAR_BLACK_LUMINANCE_THRESHOLD),
            Some(true)
        );
    }

    #[test]
    fn bright_grayscale_bytes_are_not_near_black() {
        let frame = synthetic_frame(250);
        assert_eq!(mean_luminance(&frame), Some(250.0));
        assert_eq!(
            is_near_black(&frame, DEFAULT_NEAR_BLACK_LUMINANCE_THRESHOLD),
            Some(false)
        );
    }

    #[test]
    fn grayscale_luminance_ignores_stride_padding_beyond_width() {
        // width=4, stride=6: each row has 2 padding bytes (set to a bright value) that must not
        // be counted as luminance samples.
        let mut pixels = Vec::new();
        for _ in 0..2 {
            pixels.extend_from_slice(&[0, 0, 0, 0, 255, 255]);
        }
        let frame = frame_with(PixelFormat::Grayscale, 6, pixels);
        assert_eq!(mean_luminance(&frame), Some(0.0));
    }

    #[test]
    fn yuyv_luminance_reads_only_the_y_bytes() {
        // 4 pixels/row as 2 macropixels: Y0 U Y1 V, Y2 U Y3 V. All Y bytes are 100, all
        // chroma bytes are 0 so a naive full-byte average would be wrong.
        let row = [100u8, 0, 100, 0, 100, 0, 100, 0];
        let mut pixels = Vec::new();
        pixels.extend_from_slice(&row);
        pixels.extend_from_slice(&row);
        let frame = frame_with(PixelFormat::Yuyv, 8, pixels);
        assert_eq!(mean_luminance(&frame), Some(100.0));
    }

    #[test]
    fn nv12_luminance_reads_only_the_luma_plane_rows() {
        // Two luma rows of width 4, followed by a chroma-plane row that must not be sampled.
        let mut pixels = vec![50u8; 4];
        pixels.extend(vec![50u8; 4]);
        pixels.extend(vec![255u8; 4]); // chroma plane row, outside `height`
        let frame = frame_with(PixelFormat::Nv12, 4, pixels);
        assert_eq!(mean_luminance(&frame), Some(50.0));
    }

    #[test]
    fn rgb_and_bgr_luminance_averages_all_channel_bytes() {
        let mut pixels = Vec::new();
        for _ in 0..(4 * 2) {
            pixels.extend_from_slice(&[10u8, 20, 30]); // mean = 20 per pixel
        }
        let rgb = frame_with(PixelFormat::Rgb, 12, pixels.clone());
        let bgr = frame_with(PixelFormat::Bgr, 12, pixels);
        assert_eq!(mean_luminance(&rgb), Some(20.0));
        assert_eq!(mean_luminance(&bgr), Some(20.0));
    }

    #[test]
    fn mjpeg_luminance_is_indeterminate() {
        let frame = frame_with(PixelFormat::Mjpeg, 4, vec![0u8; 8]);
        assert_eq!(mean_luminance(&frame), None);
        assert_eq!(
            is_near_black(&frame, DEFAULT_NEAR_BLACK_LUMINANCE_THRESHOLD),
            None
        );
    }

    #[test]
    fn capture_queue_drops_oldest_once_full() {
        let mut queue = CaptureQueue::new(2);
        queue.push_drop_oldest(TimestampedFrame::new(synthetic_frame(1)));
        queue.push_drop_oldest(TimestampedFrame::new(synthetic_frame(2)));
        assert_eq!(queue.dropped_count(), 0);
        queue.push_drop_oldest(TimestampedFrame::new(synthetic_frame(3)));
        assert_eq!(queue.dropped_count(), 1);
        assert_eq!(queue.len(), 2);

        let first = queue.pop().expect("queue should still hold two frames");
        assert_eq!(
            first.frame.pixels[0], 2,
            "oldest frame (byte=1) should have been dropped"
        );
        let second = queue.pop().expect("queue should hold one more frame");
        assert_eq!(second.frame.pixels[0], 3);
        assert!(queue.is_empty());
    }

    #[test]
    fn capture_queue_never_exceeds_configured_bound() {
        let mut queue = CaptureQueue::new(5);
        for byte in 0..100u8 {
            queue.push_drop_oldest(TimestampedFrame::new(synthetic_frame(byte)));
            assert!(queue.len() <= queue.capacity());
        }
        assert_eq!(queue.len(), 5);
        assert_eq!(queue.dropped_count(), 95);
    }

    fn roi(n: u32) -> Roi {
        Roi {
            x: n,
            y: n,
            width: 100,
            height: 100,
        }
    }

    #[test]
    fn tracker_locks_on_success_and_degrades_through_weak_then_lost() {
        let t0 = Instant::now();
        let mut tracker = RoiTracker::new(roi(0), t0);
        assert_eq!(tracker.state(), TrackingState::LostRecent);

        tracker.on_decode_success(roi(1));
        assert_eq!(tracker.state(), TrackingState::Locked);
        assert_eq!(tracker.tracked_roi(), Some(roi(1)));

        tracker.on_decode_failure(t0);
        assert_eq!(tracker.state(), TrackingState::Weak);

        tracker.on_decode_failure(t0 + Duration::from_millis(500));
        assert_eq!(tracker.state(), TrackingState::LostRecent);

        tracker.on_decode_failure(t0 + Duration::from_millis(2_500));
        assert_eq!(tracker.state(), TrackingState::LostLong);

        tracker.on_decode_success(roi(2));
        assert_eq!(tracker.state(), TrackingState::Locked);
    }

    #[test]
    fn locked_state_always_targets_tracked_roi() {
        let mut tracker = RoiTracker::new(roi(0), Instant::now());
        tracker.on_decode_success(roi(1));
        for _ in 0..5 {
            assert_eq!(tracker.next_decode_target(), DecodeTarget::TrackedRoi);
        }
    }

    #[test]
    fn weak_state_alternates_tracked_and_expanded_roi() {
        let t0 = Instant::now();
        let mut tracker = RoiTracker::new(roi(0), t0);
        tracker.on_decode_success(roi(1));
        tracker.on_decode_failure(t0);
        assert_eq!(tracker.state(), TrackingState::Weak);

        let targets: Vec<DecodeTarget> = (0..4).map(|_| tracker.next_decode_target()).collect();
        assert_eq!(
            targets,
            vec![
                DecodeTarget::TrackedRoi,
                DecodeTarget::ExpandedRoi,
                DecodeTarget::TrackedRoi,
                DecodeTarget::ExpandedRoi
            ]
        );
    }

    #[test]
    fn lost_recent_always_targets_search_roi() {
        let mut tracker = RoiTracker::new(roi(0), Instant::now());
        for _ in 0..4 {
            assert_eq!(tracker.next_decode_target(), DecodeTarget::SearchRoi);
        }
    }

    #[test]
    fn lost_long_periodically_targets_full_frame() {
        let t0 = Instant::now();
        let mut tracker = RoiTracker::new(roi(0), t0);
        tracker.on_decode_failure(t0 + Duration::from_secs(3));
        assert_eq!(tracker.state(), TrackingState::LostLong);

        let targets: Vec<DecodeTarget> = (0..6).map(|_| tracker.next_decode_target()).collect();
        assert_eq!(
            targets,
            vec![
                DecodeTarget::SearchRoi,
                DecodeTarget::SearchRoi,
                DecodeTarget::FullFrame,
                DecodeTarget::SearchRoi,
                DecodeTarget::SearchRoi,
                DecodeTarget::FullFrame,
            ]
        );
    }

    const JOB_COUNT: u8 = 50;

    #[test]
    fn decode_workers_process_every_job_exactly_once() {
        let (job_tx, job_rx) = mpsc::channel::<DecodeJob>();
        let processed = std::sync::Arc::new(AtomicUsize::new(0));
        let processed_clone = std::sync::Arc::clone(&processed);

        let (handles, result_rx) = spawn_decode_workers(2, job_rx, move |job: DecodeJob| {
            processed_clone.fetch_add(1, Ordering::SeqCst);
            job.frame.frame.pixels[0]
        });

        for byte in 0..JOB_COUNT {
            job_tx
                .send(DecodeJob {
                    frame: TimestampedFrame::new(synthetic_frame(byte)),
                    target: DecodeTarget::TrackedRoi,
                })
                .expect("worker channel should still be open");
        }
        drop(job_tx);

        let mut results: Vec<u8> = (0..JOB_COUNT)
            .filter_map(|_| result_rx.recv().ok())
            .collect();
        for handle in handles {
            handle
                .join()
                .expect("decode worker thread should not panic");
        }

        results.sort_unstable();
        assert_eq!(results, (0..JOB_COUNT).collect::<Vec<u8>>());
        assert_eq!(processed.load(Ordering::SeqCst), usize::from(JOB_COUNT));
    }
}

# 04. Camera and Optical Pipeline

## 1. Design objectives

The optical channel is lossy, asynchronous, and hardware-dependent. The camera pipeline must maximize the probability of decoding the latest visible symbol while keeping latency bounded. It must not attempt to process every captured frame.

Primary objectives:

- keep capture independent of QR decoding;
- discard stale frames rather than build latency;
- track the opposite display's QR region;
- adapt display duration and payload density;
- expose understandable calibration guidance;
- isolate native camera failure from protocol state;
- support replacement camera backends.

## 2. Initial hardware profile

The initial Windows certification profile is:

| Component | Baseline |
|---|---|
| Camera resolution | 1280×720 preferred; 1920×1080 optional |
| Camera frame rate | 30 fps preferred; 15 fps minimum supported |
| Display refresh | 60 Hz or higher |
| QR display region | at least 640 logical pixels, scaled by DPI |
| QR color | black modules on white background |
| Camera-to-screen distance | approximately 30–120 cm |
| Lighting | stable indoor lighting, no direct glare |

The software must inspect actual capabilities. It must not assume that a requested format was accepted.

## 3. Camera backend selection

### 3.1 Interface

All camera integrations implement `CameraBackend` and `CameraStream` from the architecture document.

### 3.2 Initial backend

Use Nokhwa with native input features for the first implementation because it provides a cross-platform Rust camera abstraction. Pin the exact version in `Cargo.lock`, maintain a compatibility test matrix, and keep all Nokhwa types inside `otx-camera`.

### 3.3 Fallback strategy

If a certified Windows camera cannot operate reliably through the primary backend, implement a second adapter using one of:

1. a small Windows Media Foundation module using the `windows` crate;
2. ZXing-independent OpenCV capture behind an optional feature;
3. a separately bundled C/C++ capture adapter with a stable C ABI.

A fallback adapter must not change session or protocol APIs.

## 4. Device enumeration

Enumeration result:

```rust
pub struct CameraDevice {
    pub id: CameraId,
    pub display_name: String,
    pub backend: CameraBackendId,
    pub is_virtual: bool,
    pub stable_id_quality: StableIdQuality,
}
```

Rules:

- physical and virtual devices must be visibly distinguished;
- default selection prefers the last successful physical camera;
- device indexes alone are not persisted unless no stable identifier exists;
- a missing persisted device falls back to selection UI rather than silently using another camera;
- enumeration errors map to stable error codes.

## 5. Format negotiation

Probe candidate formats in this order:

1. 1280×720 at 30 fps;
2. 1920×1080 at 30 fps;
3. 1280×720 at 15 fps;
4. 640×480 at 30 fps;
5. highest supported format whose measured decode throughput is acceptable.

Preferred input frame formats:

1. grayscale if natively provided;
2. YUYV/NV12 with direct luminance extraction;
3. MJPEG with native decode;
4. RGB/BGR as fallback.

After opening, record the actual width, height, frame rate, and pixel format. A format is certified only after 60 seconds of stable capture without frame starvation or release failure.

## 6. Capture loop

Pseudo-code:

```rust
loop {
    match stream.next_frame(deadline) {
        Ok(frame) => {
            metrics.capture_ok += 1;
            raw_queue.push_drop_oldest(TimestampedFrame::new(frame));
        }
        Err(CameraError::Timeout) => {
            metrics.capture_timeout += 1;
            continue;
        }
        Err(err) if err.is_recoverable() => {
            notify(CameraStatus::Degraded(err.code()));
            reopen_with_backoff()?;
        }
        Err(err) => return Err(err),
    }
}
```

The capture thread owns the stream. No other thread calls camera APIs.

## 7. Frame preprocessing

### 7.1 Luminance

QR decoding should use a luminance plane when possible. Conversion rules must avoid an unnecessary full-resolution RGB allocation.

### 7.2 Region of interest

Maintain two regions:

- `tracked_roi`: last confidently decoded QR quadrilateral expanded by a configurable margin;
- `search_roi`: expected opposite-screen area configured during calibration.

Decode schedule:

| Tracking state | Decode behavior |
|---|---|
| locked | decode tracked ROI every available job |
| weak | alternate tracked ROI and expanded ROI |
| lost < 2 s | decode search ROI |
| lost ≥ 2 s | periodic full-frame search, then search ROI |

Full-frame decoding is expensive and should not run for every camera frame.

### 7.3 Perspective and rotation

ZXing-C++ performs QR detection and perspective handling. Pre-warp is not required for the primary path. However, the tracker may create a rectified preview and geometry metrics. If a decode fails repeatedly while finder-like geometry remains stable, a secondary rectified decode attempt may be scheduled.

### 7.4 Image variants

For each selected camera frame, submit at most the following variants in order until decode succeeds:

1. original luminance ROI;
2. contrast-normalized luminance ROI;
3. 180-degree rotation if orientation is unknown;
4. rectified ROI when tracker confidence is high.

Do not create all variants unconditionally.

## 8. Decoder configuration

The standard QR adapter should request only QR Code format, not all barcode formats. It should:

- return raw bytes, not implicitly converted text;
- report corner positions;
- enable harder search only in calibration or degraded mode;
- cap the number of symbols accepted per image;
- reject text-only transformations that alter arbitrary binary bytes;
- record decode duration and failure reason category where available.

The Rust wrapper is compiled with the bundled ZXing-C++ core for reproducible packaging.

## 9. QR rendering

### 9.1 Profile table

The code contains a reviewed static profile table rather than arbitrary QR settings from untrusted peers.

Example profile fields:

```rust
pub struct QrProfile {
    pub id: ProfileId,
    pub max_frame_bytes: u16,
    pub ecc: QrEcc,
    pub quiet_zone_modules: u8,
    pub target_module_pixels: u8,
    pub min_hold_ms: u16,
    pub max_target_fps: u8,
}
```

Do not hard-code a claimed QR byte capacity without testing the actual encoder. During startup tests, attempt to encode the profile's maximum frame size. A profile failing its self-test is disabled.

### 9.2 Pixel-perfect display

- the QR adapter returns a row-major, bit-packed module matrix including the quiet zone;
- compute `module_px = floor(min(canvas_width, canvas_height) / matrix_dimension)` and require it to
  meet the active profile minimum;
- set the canvas backing size to `matrix_dimension × module_px`, not merely its CSS size;
- render every module as one integer-aligned filled rectangle or expand into an integer-scaled
  monochrome buffer;
- disable `imageSmoothingEnabled`, bilinear filtering, CSS scaling, zoom transitions, and transforms;
- center the optical canvas in a stable panel whose layout does not change during transfer;
- keep status decoration outside the quiet zone and use full-opacity black/white in compatibility mode;
- hash the matrix bytes in debug builds so display acknowledgements can be correlated without logging
  payload data.

### 9.3 Frame scheduling

A rendered symbol has:

```rust
pub struct ScheduledSymbol {
    pub frame_sequence: u32,
    pub presentation_token: [u8; 16],
    pub symbol: Arc<RenderedSymbol>,
    pub requested_at: Instant,
    pub visible_from: Option<Instant>,
    pub minimum_visible_until: Option<Instant>,
    pub logical_kind: FrameClass,
}
```

The UI reports presentation only after the browser's next animation frame. The scheduler validates the
current token, starts the hold timer, and advances only after the minimum hold elapsed and the next
symbol is ready. If encoding or UI acknowledgement is late, it repeats the current symbol; it never
displays a blank region. The scheduler records presentation-ack latency and pauses rate upgrades when
p95 latency exceeds one nominal frame interval.

## 10. Calibration protocol

Calibration has five phases.

### Phase 1: camera readiness

- open selected camera;
- verify frames arrive for two seconds;
- measure actual FPS and timestamp jitter;
- detect privacy shutter or near-black image heuristically;
- verify the camera can be released and reopened in a diagnostic preflight test when requested.

### Phase 2: coarse symbol discovery

Display a large low-density calibration QR for at least 500 ms per frame. The peer reports:

- decoded/not decoded;
- QR corner points;
- apparent module size estimate;
- decode time;
- brightness percentiles;
- clipping ratio.

### Phase 3: profile sweep

Try a bounded sequence of profiles from robust to dense. Each profile runs for at least 20 unique symbols or three seconds. Record:

- success ratio;
- median and p95 decode latency;
- duplicate ratio;
- frame-to-observation latency;
- corner stability.

### Phase 4: rate sweep

At the selected density, test target rates such as 3, 5, 8, 10, and 12 fps, stopping when quality drops below the acceptance threshold.

### Phase 5: negotiated start

Choose a conservative operating point:

```text
selected_fps = highest_tested_fps_with_success >= 97% minus one step
selected_profile = densest_profile_with_success >= 97% and p95_decode < hold_time
```

Calibration results are session-specific.

## 11. Adaptive controller

Metrics use a rolling two-second fast window and a ten-second stability window.

### 11.1 Controller inputs

- observed unique frames;
- duplicate frames;
- CRC failures;
- authentication failures;
- median and p95 decode latency;
- ACK round-trip estimate;
- decoder queue depth;
- apparent QR pixel area;
- block recovery overhead.

### 11.2 Rate algorithm

Initial target: five QR frames per second.

Every two seconds:

```text
if success_ratio < 0.70 or decoder_queue_p95 > 1:
    target_fps = max(2, floor(target_fps * 0.75))
    stable_up_windows = 0
else if success_ratio >= 0.92 and decoder_queue_p95 == 0 and p95_decode < 0.65 * hold_time:
    stable_up_windows += 1
    if stable_up_windows >= 3:
        target_fps = min(profile.max_fps, target_fps + 1)
        stable_up_windows = 0
else:
    stable_up_windows = 0
```

Profile density changes are slower and require 30 seconds of stable quality. A downgrade happens immediately after repeated poor windows; an upgrade changes only one profile step.

### 11.3 Anti-aliasing timing

The sender should avoid rates that repeatedly synchronize badly with camera exposure. If decode success oscillates with stable geometry, adjust hold time by a small jittered step, for example ±7 ms, bounded by the profile minimum.

The jitter schedule is deterministic per session and does not alter protocol sequence.

## 12. Link quality classification

| Classification | Conditions | UI guidance |
|---|---|---|
| Excellent | ≥ 97% success, low latency, no queue backlog | none |
| Good | 90–96% success | normal |
| Fair | 75–89% success or repeated profile downgrade | move closer or reduce glare |
| Poor | 30–74% success | transfer pauses bulk scheduling |
| Lost | no valid peer frame for 5 seconds | check alignment/camera |

Text labels accompany any icon or color.

## 13. Preview path

The preview is diagnostic and must not compete with decode processing.

- downscale to no more than 640×360;
- overlay ROI and detected corners in the backend when practical;
- encode as moderate-quality JPEG or send RGBA through a Tauri channel;
- default to 5 fps, maximum 10 fps;
- suspend preview when CPU pressure threatens decode throughput;
- never write preview frames to disk by default.

## 14. Camera controls

Manual focus/exposure controls vary by device. The app may attempt supported controls but must handle unsupported operations.

Suggested order:

1. allow autofocus to settle during calibration;
2. if continuous autofocus causes oscillation and the backend supports it, lock focus after stable QR detection;
3. if exposure pumping is detected and supported, lock exposure after calibration;
4. restore prior or automatic behavior on session end when possible.

No control failure should terminate a session if decoding remains viable.

## 15. Optical test fixture

The automated testkit transforms rendered QR images through:

- perspective warp;
- Gaussian blur;
- motion blur;
- brightness and contrast shifts;
- partial glare mask;
- camera noise;
- JPEG compression;
- scale reduction;
- frame drop, duplication, and delay;
- rolling-shutter-like horizontal blending between consecutive QR frames.

Each transformation uses a recorded seed in failures.

## 16. Camera compatibility record

For every tested device, record:

```json
{
  "vendor_model": "...",
  "os_build": "...",
  "backend": "...",
  "driver": "...",
  "formats_tested": [],
  "selected_format": "1280x720@30",
  "release_reopen_ok": true,
  "decode_profile": "qr-safe-03",
  "median_verified_kib_s": 0,
  "notes": ""
}
```

This record is development evidence, not telemetry.

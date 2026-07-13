# 07. UI/UX Specification

## 1. UX principles

1. The app must make the physical link understandable.
2. The QR symbol is functional content; visual decoration must not reduce decode quality.
3. Users need clear corrective actions, not raw technical errors.
4. Security state must be explicit: unpaired, encrypted-unverified, verified, interrupted, completed.
5. Transfer progress is based on verified bytes.
6. Technical diagnostics are available but not forced into the primary workflow.

## 2. Main window layout

Minimum supported window: 1100×720 logical pixels.

```text
┌──────────────────────────────────────────────────────────────────────┐
│ App / Session status / Settings                                     │
├─────────────────────────┬────────────────────────────────────────────┤
│                         │ Camera preview / alignment overlay         │
│ Large QR transmit area  │                                            │
│                         ├────────────────────────────────────────────┤
│                         │ Current step, link status, transfer list   │
├─────────────────────────┴────────────────────────────────────────────┤
│ Primary action                 Secondary action       Diagnostics    │
└──────────────────────────────────────────────────────────────────────┘
```

The QR area should use the largest stable square available and remain fixed during an active optical frame.

## 3. Screen states

### 3.1 Welcome / setup

Content:

- `Send or receive without a network` explanation;
- camera selector;
- destination folder summary;
- `Start pairing` primary button;
- privacy statement: no account, server, or network required;
- link to camera diagnostics.

Validation before start:

- camera exists;
- camera permission available;
- destination directory valid for receive-capable mode;
- sufficient initial free space for configured policy.

### 3.2 Alignment

Left: large HELLO/calibration QR.  
Right: live preview with target guide.

Status messages progress through:

1. `Opening camera…`
2. `Show this screen to the other computer.`
3. `Looking for the other computer's code…`
4. `Code found. Measuring the link…`
5. `Link ready.`

Action guidance examples:

- `Move the computers closer so the code fills more of the guide.`
- `Reduce glare on the other screen.`
- `The camera image is too dark. Check the privacy shutter.`
- `The other code is partly outside the camera view.`

### 3.3 Verification

Display:

```text
Compare this code on both computers

                 042 781

[The codes match]       [Cancel]
```

Security text:

- before local confirmation: `Encrypted key established; peer not yet verified.`
- after local confirmation, before peer: `Waiting for confirmation on the other computer.`
- established: `Verified encrypted session.`

The six-digit code must be large and not placed inside the QR quiet zone.

### 3.4 Session home

Once paired:

- peer label, generic by default;
- verified badge;
- link-quality text;
- `Add files` button;
- incoming-offer panel;
- current transfers;
- session timer and disconnect action.

Users may queue files in both directions.

### 3.5 Incoming batch review

Show:

- sender label;
- file count;
- each sanitized filename and size;
- total size;
- destination directory;
- collision policy;
- available disk space;
- accept selected, accept all, or reject.

Do not preview or execute content.

### 3.6 Transfer view

Each stream row:

```text
filename.ext
Verified 34.2 MiB of 100 MiB     34%
18.7 KiB/s verified              ETA 58 min
[Pause] [Cancel]
```

Session-level panel:

- `Link: Good`;
- calibration suggestions when degraded;
- QR profile and current fps only in expanded details;
- both-direction aggregate progress.

Progress bars must distinguish:

- optically received but not verified;
- verified block progress;
- final digest/commit step.

The main percentage uses verified logical bytes.

### 3.7 Link interruption

Overlay without discarding transfer state:

```text
Optical link interrupted
No valid code has been received for 7 seconds.

• Keep both code areas visible.
• Check the camera privacy shutter.
• Avoid moving the windows.

Transfer will remain available for 1:53.
[End session]
```

When the link returns, resume automatically after valid authenticated frames.

### 3.8 Completion

For received files:

- `Verified and saved`;
- final filename and folder;
- SHA-256 available under details;
- `Open folder` action;
- no automatic file launch.

For sent files:

- `Receiver verified and saved the file.`

### 3.9 Error view

Show stable title, plain-language explanation, corrective action, correlation ID, and optional diagnostics link.

Example:

```text
Could not save the incoming file
The destination drive does not have enough free space.

Choose another destination or free at least 2.4 GiB.
Error: OTX-STORAGE-FULL
Correlation: 8D2A…
```

## 4. Settings

### General

- destination directory;
- collision policy;
- close behavior;
- start minimized, default off;
- remember last camera, default on;
- theme.

### Camera

- device;
- preferred resolution/frame rate;
- mirror preview only; decoder always receives original orientation metadata;
- autofocus/exposure options when supported;
- run compatibility test.

### Receive policy

- always ask, default;
- reject incoming transfers;
- optional future trusted-device rules.

### Privacy and diagnostics

- log level;
- log retention days;
- export support bundle;
- clear partial transfers;
- network/update policy summary.

### Advanced

- maximum incoming file size;
- maximum session idle time;
- compatibility profile lock;
- disable compression;
- disable RaptorQ for troubleshooting;
- developer protocol trace only in development builds.

## 5. Accessibility

- all controls keyboard accessible;
- focus order follows workflow;
- status changes announced through ARIA live regions without excessive repetition;
- color is never the only indicator;
- high-contrast system mode respected;
- QR must retain black/white contrast regardless of theme;
- animations outside QR area respect reduced-motion preference;
- verification code is grouped visually but read as six digits.

## 6. DPI and scaling

At each symbol presentation:

1. compute the available **canvas backing-pixel** square from logical size and device scale factor;
2. calculate the largest integer `module_px` that fits the received module-matrix dimension;
3. reject presentation locally when `module_px` is below the active profile minimum and request a profile downgrade;
4. resize the canvas backing store to the exact matrix size multiplied by `module_px`;
5. paint the bit-packed matrix with smoothing disabled and without CSS scaling;
6. wait for the next animation frame, then acknowledge the current presentation token to Rust;
7. re-render only after a scale-factor/window-size change or a new token.

Window resizing during active transfer is allowed, but symbol advancement pauses while a safe integer-scaled render is prepared. The previous valid symbol remains visible throughout the transition.

## 7. Notifications

Local OS notifications may be used for:

- incoming batch waiting for approval;
- transfer completed;
- transfer failed while window is hidden.

Notifications must not include sensitive filenames unless the user enables that setting.

## 8. Tray behavior

If tray mode is enabled:

- QR transmission cannot continue while the window is hidden because the display is the transmitter;
- hiding during active transfer therefore pauses outgoing optical data;
- receiving also requires the QR control region to remain visible to the peer, so full session continuation in tray is not supported unless a dedicated always-on-top symbol window remains visible;
- close prompt must explain this constraint.

Recommended release behavior: keep the transfer window visible and prevent accidental close.

## 9. Dedicated symbol window option

A later refinement may create a borderless always-on-top symbol window placed near the webcam. The main UI can then be separate. Release 1 should retain a single-window design unless usability testing proves a strong need.

## 10. Localization

- source UI strings use keys, not inline text;
- English and Korean are initial languages;
- protocol error codes are language-independent;
- filenames are displayed as valid Unicode but storage sanitization follows OS rules;
- UI layouts allow at least 30% text expansion.

## 11. User-visible terminology

Prefer:

- `Optical link` rather than `network`;
- `Verification code` rather than `SAS`;
- `Verified bytes` rather than `decoded packets`;
- `Link interrupted` rather than `timeout`;
- `Compatibility mode` and `Performance mode` rather than raw codec names.

Technical terminology is available in diagnostics.

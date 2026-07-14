# 20. User Support Guide

This is the user-facing support guide required by `docs/01_PRODUCT_REQUIREMENTS.md`
FR-DIAG-004 ("every user-visible failure MUST map to a stable error code documented in the
support guide") and `docs/08_IMPLEMENTATION_GOALS.md` Goal 8 ("add user-facing support guide").
It is written for the person using the app, not for developers — see
`docs/07_UI_UX_SPECIFICATION.md` for the underlying screen specification and
`crates/otx-observability/src/error.rs` for the engineering source of truth this guide is
generated from by hand (keep them in sync when either changes).

## 1. What is OTX?

OTX (Optical Transfer eXchange) sends files between two computers by displaying and reading a
sequence of QR-style codes on their screens through their webcams. No network connection,
account, or server is used or required. Both computers must have a camera and be positioned so
each can see the other's screen.

## 2. Getting started

1. Open the app on both computers.
2. On the **Welcome** screen, confirm your camera is selected and the destination folder (for
   receiving files) is set. The app checks that a camera exists, camera permission is available,
   the destination folder is usable, and there is enough free space before letting you continue.
3. Press **Start pairing**. The app shows a large code (the **Alignment** screen); point each
   computer's camera at the other computer's screen.
4. Status messages guide you through the process: `Opening camera…` → `Show this screen to the
   other computer.` → `Looking for the other computer's code…` → `Code found. Measuring the
   link…` → `Link ready.`
5. If the code isn't found quickly, the app suggests specific adjustments: move the computers
   closer, reduce glare on the other screen, or check whether the camera's privacy shutter is
   closed (a closed shutter looks like a solid dark image to the camera).

## 3. Verifying the connection

Once a link is established, both computers show the same six-digit **verification code**
(displayed as two groups of three, e.g. `042 781`). Compare it on both screens:

- Before you confirm: `Encrypted key established; peer not yet verified.`
- After you confirm, before the other person confirms: `Waiting for confirmation on the other
  computer.`
- Once both confirm: `Verified encrypted session.`

Only confirm if the code matches exactly on both computers — this proves neither the encrypted
channel nor the optical link were tampered with.

## 4. Sending and receiving files

Once verified, either side can add files with **Add files**. The receiving side sees an
**incoming batch review**: sender label, file count, each file's name and size, total size,
destination folder, what happens if a name collides with an existing file, and available disk
space — before anything is accepted. You can accept everything, accept only some files, or
reject the batch. Files are never previewed or executed automatically.

Progress is always reported in **verified** bytes, not just "received" bytes — a file only counts
toward completion once its content has been error-corrected and integrity-checked, not merely
optically captured.

## 5. If the link is interrupted

If no valid code has been read for about 7 seconds, an overlay explains that the optical link is
interrupted without discarding your transfer progress. It suggests: keep both code areas visible,
check the camera privacy shutter, and avoid moving the windows. The transfer stays available for
a couple of minutes; if the link returns before then, it resumes automatically.

## 6. When a transfer finishes

For a **received** file: the app shows `Verified and saved`, the final filename and folder, and
offers `Open folder` (files are never opened or run automatically). The SHA-256 checksum is
available under details if you want to verify it independently. For a **sent** file, the app
confirms `Receiver verified and saved the file.`

## 7. Error codes

Every error the app can show you carries a **stable error code** in the form `DOMAIN-NUMBER` or
`ERR_NAME` (`docs/14_CODING_STANDARDS.md` §4) and a **correlation ID** (a short random ID, e.g.
`8D2A…`) you can quote when asking for help — it lets a diagnostics export be matched to exactly
the failure you saw, without exposing file names or paths.

Each code below is followed by what it means and what to do about it. "Recoverable" means the app
retries or resumes on its own. "Needs your action" means the app is waiting on you to do
something specific. "Session ended" means the current operation or connection cannot continue and
you'll need to start again.

### Camera

| Code | Meaning | What to do |
|---|---|---|
| `CAMERA-TIMEOUT` | No frame arrived from the camera in time. | Recoverable — the app retries automatically. If it keeps happening, check the privacy shutter. |
| `CAMERA-NOT-FOUND` | The selected camera is no longer present. | Needs your action — pick a different camera in Settings. |
| `CAMERA-FORMAT-UNSUPPORTED` | No usable video format could be negotiated with this camera. | Session ended — try a different camera, or contact support with your diagnostics export. |
| `CAMERA-DISCONNECTED` | The camera was unplugged or otherwise disconnected while in use. | Recoverable — reconnect the camera; the app automatically reopens it. |
| `CAMERA-PERMISSION-DENIED` | The operating system blocked camera access. | Needs your action — grant camera permission to the app in your OS privacy settings, then retry. |
| `CAMERA-BUSY` | Another application is currently using this camera. | Needs your action — close the other application (e.g. a video call) using the camera, then retry. |
| `CAMERA-ENUMERATION-FAILED` | The app could not list available cameras at all. | Session ended — contact support with your diagnostics export. |
| `CAMERA-BACKEND-FAILURE` | An unexpected camera-driver failure occurred. | Session ended — contact support with your diagnostics export. |

### Storage and files

| Code | Meaning | What to do |
|---|---|---|
| `ERR_STORAGE_FULL` | Not enough free space at the destination to receive the file(s). | Session ended — choose another destination or free space, then retry (see `docs/07` §3.9's example: `Choose another destination or free at least 2.4 GiB.`). |
| `ERR_STORAGE_IO` | A file-system operation failed (permissions, a locked file, a name collision that needs a decision, and similar). | May need your action — check destination folder permissions, or resolve the naming collision the app describes; otherwise contact support. |
| `ERR_DIGEST_MISMATCH` | The received file's checksum did not match what the sender promised. | Session ended — the transfer is not trusted; retry the transfer. |
| `ERR_MANIFEST_INVALID` | The sender's file description was unsafe or internally inconsistent (for example, an unsafe file name). | Session ended — contact support with your diagnostics export; this indicates a sender-side or compatibility problem, not something you can fix locally. |
| `ERR_RESUME_STATE` | A saved resume journal or partial file no longer matches what's expected (corrupted, from an incompatible app version, or the source file changed). | Session ended — the app will offer to restart that transfer from the beginning. |
| `ERR_RESUME_AUTH` | The saved credential that authorizes resuming a transfer did not check out. | Session ended — restart the transfer from the beginning; this can happen if a previous attempt was interrupted very early. |

### Forward error correction (FEC)

| Code | Meaning | What to do |
|---|---|---|
| `ERR_FEC_DECODE` | A block of the file could not be reconstructed from the optical symbols received. | Session ended — contact support with your diagnostics export; this usually points to a very degraded optical link rather than something to fix in settings. |

### Optical link and protocol

These codes describe problems in the low-level optical frame protocol between the two computers.
They are almost always shown together with plain-language guidance (see §2–§5 above); the code
itself is mainly useful for diagnostics.

| Code | Meaning |
|---|---|
| `ERR_BAD_MAGIC` | A decoded optical frame did not start with the expected marker bytes. |
| `ERR_BAD_HEADER_CRC` | A decoded frame's header failed its integrity check. |
| `ERR_BAD_FRAME_CRC` | A decoded frame's body failed its integrity check. |
| `ERR_UNSUPPORTED_VERSION` | The two computers could not agree on a compatible protocol version. |
| `ERR_UNSUPPORTED_FRAME` | A frame type was received that this app version does not understand and cannot safely ignore. |
| `ERR_FRAME_TOO_LARGE` | A decoded frame exceeded the size both computers agreed on. |
| `ERR_SESSION_MISMATCH` | A frame referenced a different session than the one currently active. |
| `ERR_REPLAY` | A frame's sequence number was outside the allowed window (a possible replay). |
| `ERR_AUTH_FAILED` | A frame failed its encryption/authentication check. |
| `ERR_NONCE_COLLISION` | A rare handshake coincidence occurred; the app will automatically retry the handshake. |
| `ERR_SAS_REJECTED` | You (or the other person) indicated the verification code did **not** match. |
| `ERR_USER_CANCELLED` | You cancelled the operation locally. |
| `ERR_TIMEOUT` | A session or operation took too long and was abandoned. |
| `ERR_INTERNAL` | An unexpected internal failure not covered by a more specific code above. |

For any code not listed as "Recoverable," export a support bundle (**Settings → Privacy and
diagnostics → Export support bundle**) and include the correlation ID shown on the error screen.

## 8. Camera compatibility

The app can run a camera compatibility check (**Settings → Camera → Run compatibility test**,
or `camera-probe compat-record` for developers) that records: the camera's vendor/model, your OS
build, the capture backend and driver in use, formats tested, the format actually selected,
whether the camera survives being released and reopened, and (if measured) achieved transfer
speed. This is development/diagnostic evidence, not telemetry — it is never sent anywhere
automatically.

A compatibility matrix across many camera models is intended for a future release once tested on
more hardware. The only entry verified so far, from this project's own development machine:

```json
{
  "vendor_model": "Integrated Camera",
  "os_build": "Windows 11 Pro 10.0.26200",
  "backend": "nokhwa-msmf",
  "driver": "nokhwa-msmf/MediaFoundation",
  "formats_tested": ["640x480@30"],
  "selected_format": "640x480@30",
  "release_reopen_ok": true,
  "decode_profile": "qr-safe-03",
  "median_verified_kib_s": 0,
  "notes": ""
}
```

If your camera reports a near-black image in this check, verify its physical privacy shutter (if
it has one) is open and lighting is adequate before assuming it's a compatibility problem.

## 9. Accessibility

- Every control can be operated with the keyboard alone; focus order follows the workflow.
- Status changes (link quality, pairing progress, transfer state) are announced to screen readers
  through ARIA live regions, without repeating themselves excessively.
- Color is never the only way information is conveyed — text labels always accompany status
  icons or colors.
- The app respects your system's high-contrast mode and reduced-motion preference (animations
  outside the QR display area are skipped when reduced motion is requested).
- The verification code is grouped visually into two triplets for readability but is announced to
  assistive technology as six individual digits.
- The interface is available in English and Korean; switch languages in **Settings → General**.

## 10. Getting more help

1. Note the **correlation ID** shown with the error, if any.
2. Go to **Settings → Privacy and diagnostics → Export support bundle**. This produces a local
   file containing stable error codes, redacted logs, and metrics — never file contents, QR
   payload bytes, or full file paths.
3. Share the exported bundle and the correlation ID through whatever channel your organization or
   this project's issue tracker uses.

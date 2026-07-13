# 01. Product Requirements

## 1. Requirement language

The terms **MUST**, **MUST NOT**, **SHOULD**, **SHOULD NOT**, and **MAY** are normative. Each requirement has an identifier used by implementation tasks and tests.

## 2. Personas

### P1. Ordinary sender

A user needs to move a file between two nearby computers without configuring a network or using removable storage.

### P2. Restricted-environment operator

A user works with machines where networking is absent or intentionally disabled. The operator needs an explicit, observable, limited transfer mechanism.

### P3. Developer or support engineer

A technical user needs link metrics, deterministic logs, camera diagnostics, protocol traces without payload disclosure, and reproducible bug reports.

## 3. Functional requirements

### 3.1 Device discovery and pairing

- **FR-PAIR-001**: The application MUST enumerate available cameras and allow selection before pairing.
- **FR-PAIR-002**: The application MUST display a pairing QR region immediately after a camera is selected.
- **FR-PAIR-003**: Two endpoints starting simultaneously MUST deterministically elect protocol roles without user selection.
- **FR-PAIR-004**: Both endpoints MUST derive and display the same six-digit verification code before file data is accepted.
- **FR-PAIR-005**: The default policy MUST require confirmation of the verification code on both devices.
- **FR-PAIR-006**: Failure to confirm within 120 seconds MUST expire the provisional session keys.
- **FR-PAIR-007**: A new session MUST use new ephemeral key material.
- **FR-PAIR-008**: The UI MUST clearly distinguish camera permission failure, camera busy, no QR detected, and protocol mismatch.

### 3.2 Calibration

- **FR-CAL-001**: Calibration MUST estimate the visible QR bounding box, effective pixel size, blur, exposure clipping, and decode latency.
- **FR-CAL-002**: Calibration MUST select an initial QR profile from a finite supported profile table.
- **FR-CAL-003**: Calibration SHOULD complete automatically but MUST permit manual QR-size and camera selection overrides.
- **FR-CAL-004**: The UI MUST provide actionable guidance such as moving devices closer, reducing glare, or changing camera angle.
- **FR-CAL-005**: A previously selected camera format MAY be reused, but the link MUST revalidate it for each session.

### 3.3 File selection and manifest

- **FR-FILE-001**: The sender MUST support one or more files per transfer batch.
- **FR-FILE-002**: Directories are not part of release 1 unless represented as an explicitly created archive.
- **FR-FILE-003**: The manifest MUST include a sanitized display name, byte size, SHA-256, compression method, MIME hint, and transfer stream identifier.
- **FR-FILE-004**: The receiver MUST explicitly approve every incoming batch in release 1. Trusted-device auto-accept requires a future threat-model revision and is not implemented.
- **FR-FILE-005**: Filenames MUST be sanitized for the target operating system before display and storage.
- **FR-FILE-006**: The receiver MUST resolve collisions through an explicit policy: rename, overwrite after confirmation, or skip.
- **FR-FILE-007**: The receiver MUST reject paths containing traversal, absolute roots, device names, or alternate data-stream syntax.

### 3.4 Transfer

- **FR-XFER-001**: File bytes MUST be streamed from disk; the complete file MUST NOT be loaded into memory.
- **FR-XFER-002**: The transport MUST tolerate duplicate, reordered, missing, and corrupted optical frames.
- **FR-XFER-003**: A frame failing header CRC, AEAD authentication, length validation, or session validation MUST be discarded.
- **FR-XFER-004**: A sender MUST not mark a transfer complete until it receives a valid final acknowledgement.
- **FR-XFER-005**: A receiver MUST not expose the final output path until SHA-256 verification succeeds.
- **FR-XFER-006**: A user MUST be able to pause local transmission, resume, or cancel.
- **FR-XFER-007**: Temporary camera loss MUST pause progress without corrupting completed blocks.
- **FR-XFER-008**: The sender SHOULD switch between systematic data and repair frames according to receiver feedback.
- **FR-XFER-009**: Simultaneous transfers in both directions MUST have bounded fairness; neither direction may starve indefinitely.
- **FR-XFER-010**: Progress MUST be based on verified logical bytes, not merely displayed QR count.

### 3.5 Recovery and resume

- **FR-RESUME-001**: Transfer state MUST be journaled at verified block boundaries.
- **FR-RESUME-002**: Process restart MAY resume a transfer only after a fresh SAS-confirmed authenticated session and successful resume-capability verification.
- **FR-RESUME-003**: Resume state MUST NOT contain old session traffic keys, ephemeral private keys, or a reusable file-encryption key. A sender-side resume capability is a separate bearer credential and MUST be held by an OS-protected secret store, not as plaintext in the journal.
- **FR-RESUME-004**: Stale partial files MUST be discoverable and removable from settings.
- **FR-RESUME-005**: A session interrupted before any verified block MAY restart from zero rather than preserve unverified fragments.

### 3.6 Security and privacy

- **FR-SEC-001**: Application payload frames MUST be encrypted and authenticated after key establishment.
- **FR-SEC-002**: No filename or file content may be written to logs at INFO or lower severity.
- **FR-SEC-003**: Diagnostic exports MUST use stable error codes and metrics, not raw payloads.
- **FR-SEC-004**: The default build MUST NOT initiate network connections.
- **FR-SEC-005**: Analytics, advertising, telemetry, account login, cloud synchronization, and remote configuration MUST NOT be included.
- **FR-SEC-006**: Long-term trusted-device identity and automatic trust are not part of release 1.
- **FR-SEC-007**: Secret keys MUST be zeroized where the selected Rust types permit it.
- **FR-SEC-008**: Cryptographic failures MUST fail closed.

### 3.7 User interface

- **FR-UI-001**: The primary workflow MUST fit into four visible states: Set up, Pair, Review, Transfer.
- **FR-UI-002**: Link quality MUST be represented with text in addition to color.
- **FR-UI-003**: The application MUST remain usable at 125%, 150%, and 200% Windows display scaling.
- **FR-UI-004**: QR rendering MUST use exact integer module scaling with a quiet zone; CSS interpolation MUST be disabled.
- **FR-UI-005**: The application MUST prevent display sleep during an active transfer and restore the prior state afterward.
- **FR-UI-006**: Closing the main window during transfer MUST ask whether to continue in tray, cancel, or return.
- **FR-UI-007**: Keyboard navigation and screen-reader labels MUST cover the main workflow.

### 3.8 Diagnostics

- **FR-DIAG-001**: The diagnostics screen MUST show camera backend, camera format, capture FPS, decode FPS, decode success ratio, QR profile, frame hold time, queue depth, RTT, retransmission ratio, FEC overhead, and verified throughput.
- **FR-DIAG-002**: The user MAY export a JSON support bundle with redacted logs and environment metadata.
- **FR-DIAG-003**: Protocol frame payloads MUST NOT be exported unless a developer-only unsafe flag is explicitly enabled in a non-production build.
- **FR-DIAG-004**: Every user-visible failure MUST map to a stable error code documented in the support guide.

## 4. Non-functional requirements

### 4.1 Reliability

- **NFR-REL-001**: All queues between camera capture, decode, protocol, storage, and UI MUST be bounded.
- **NFR-REL-002**: Camera capture MUST use a drop-oldest policy for stale frames.
- **NFR-REL-003**: Protocol control frames MUST use a priority queue over bulk data frames.
- **NFR-REL-004**: A malformed frame MUST never cause a panic across a public decode boundary.
- **NFR-REL-005**: Temporary output MUST be fsynced at journal checkpoints where the OS supports it.

### 4.2 Performance

- **NFR-PERF-001**: QR encoding for the next frame SHOULD be completed before the current frame expires.
- **NFR-PERF-002**: Decode work MUST not execute on the Tauri UI thread.
- **NFR-PERF-003**: Preview delivery to the WebView MUST be throttled to no more than 10 fps by default.
- **NFR-PERF-004**: The camera capture queue depth MUST default to two frames.
- **NFR-PERF-005**: The protocol MUST support payload-size negotiation without changing the binary header.

### 4.3 Portability

- **NFR-PORT-001**: Core protocol, crypto, transfer, storage, and FEC crates MUST not depend on Tauri.
- **NFR-PORT-002**: Native camera and barcode dependencies MUST be isolated behind adapter crates.
- **NFR-PORT-003**: Windows-specific APIs MUST be behind `cfg(target_os = "windows")` modules.
- **NFR-PORT-004**: Protocol test vectors MUST produce identical bytes on all supported architectures.

### 4.4 Maintainability

- **NFR-MAINT-001**: Unsafe Rust MUST be prohibited outside dedicated FFI modules.
- **NFR-MAINT-002**: Every unsafe block MUST contain a `// SAFETY:` justification and have a focused test.
- **NFR-MAINT-003**: Public protocol structures MUST use explicit endian conversion and fixed-width integers.
- **NFR-MAINT-004**: Dependency licenses and advisories MUST be checked in CI.
- **NFR-MAINT-005**: The protocol version MUST be independent from the application version.

## 5. Constraints

- Standard QR is a low-bandwidth optical medium relative to networking.
- Some built-in laptop webcams do not expose reliable manual focus or exposure control.
- Display and camera frame timing can alias; the sender cannot assume each displayed frame is observed.
- A QR frame may be visible to nearby cameras. Encryption is mandatory for confidentiality.
- Camera permissions and privacy shutters can prevent operation.
- Virtual cameras may appear in enumeration but are not certified by default.

## 6. Release acceptance scenarios

### AS-01: Fresh pairing and one file

Given two clean installations, when both users open Pair mode and align the devices, both show the same code. After confirmation and receiver approval, a 10 MiB binary file arrives with matching SHA-256.

### AS-02: Temporary obstruction

During a 100 MiB transfer, the receiver camera is covered for 10 seconds. Progress stops, the UI reports optical link lost, and transfer resumes after uncovering without restarting or corrupting the file.

### AS-03: Duplicate and reordered frames

The virtual channel duplicates 10%, drops 15%, and reorders a window of 20 frames. The receiver completes the file or reports a deterministic timeout; it never emits incorrect bytes.

### AS-04: Wrong session injection

Frames from another recorded session are presented to the camera. They are rejected because session identifier, transcript keys, and AEAD authentication do not match.

### AS-05: Low-quality setup

The opposite QR occupies too few camera pixels. Calibration fails with a precise instruction to move the devices closer or enlarge the QR; the app does not begin an unreliable transfer silently.

### AS-06: Storage failure

The destination disk becomes full. The receiver stops accepting data, sends an encrypted error, preserves or removes partial data according to policy, and never reports success.

### AS-07: Bidirectional exchange

Both users select files after pairing. Scheduler fairness allows both streams to make progress, and control traffic remains responsive.

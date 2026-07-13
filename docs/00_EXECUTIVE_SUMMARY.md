# 00. Executive Summary

## 1. Product statement

Optical Transfer Desktop is an offline desktop file-transfer application that creates a bidirectional data link between two computers by using each display as a transmitter and each camera as a receiver. The initial transport uses animated standard QR codes. A reverse QR channel carries acknowledgements, link-quality measurements, capability negotiation, and retransmission requests.

The core value is not merely displaying a file as a QR animation. The product forms and manages a **duplex optical link** with session establishment, encryption, flow control, integrity verification, interruption recovery, and user-visible diagnostics.

## 2. Final architectural decisions

| Area | Decision |
|---|---|
| Repository strategy | New clean-room repository; do not fork QRTransfer or TXQR |
| Desktop framework | Tauri 2 |
| Core language | Rust 2024 edition |
| Frontend | React + TypeScript |
| Initial OS | Windows 11 x64 |
| Camera abstraction | `CameraBackend` trait, initial Nokhwa backend |
| QR encoder/decoder | Official ZXing-C++ Rust wrapper with bundled native core |
| Base transport | OTX/1 binary frames inside standard QR symbols |
| Reliability | Selective-repeat control plus RaptorQ for bulk blocks |
| Compression | Zstandard, only when the sample indicates useful reduction |
| Key exchange | Ephemeral X25519 |
| Key derivation | HKDF-SHA-256 with transcript binding |
| Encryption | ChaCha20-Poly1305 with per-direction keys and unique sequence nonces |
| Integrity | AEAD per frame plus SHA-256 per logical file |
| Pair verification | Six-digit short authentication string confirmed by the user |
| Persistence | Streaming temporary files and atomic final rename |
| Network behavior | No network access in the default build/runtime path |
| High-speed future mode | Codec plug-in API; libcimbar evaluation after standard QR release |

## 3. Why a clean-room implementation

The closest visible prior implementation, QRTransfer, demonstrates reverse-channel acknowledgements but depends on a commercial barcode SDK and does not provide a suitable licensing and production foundation. TXQR is useful protocol prior art for animated QR and fountain codes, but it is not a complete duplex desktop application. libcimbar is a valuable future high-speed codec, but it is a specialized barcode engine rather than the application architecture required here.

The project therefore reuses mature components through documented dependencies while implementing its own:

- binary frame format;
- simultaneous-handshake logic;
- session state machine;
- adaptive optical controller;
- transfer journal;
- security model;
- desktop user experience;
- release and support model.

## 4. Supported physical setup

The baseline certified setup is:

- two laptops or desktop displays facing each other;
- distance between displays and opposite cameras: approximately 30–120 cm;
- both QR regions fully visible to the opposite camera;
- 720p or better camera input;
- 60 Hz or better display;
- ordinary indoor lighting without direct glare.

These are certification targets, not hard-coded protocol requirements. The calibration flow measures the actual setup and selects parameters.

## 5. Product modes

### 5.1 Send mode

One device selects one or more files. The other device receives them. The reverse channel carries control traffic.

### 5.2 Exchange mode

Both devices can enqueue outgoing files during one paired session. Optical scheduling alternates data and control frames fairly in each direction.

### 5.3 Receive-only mode

The receiver shows control frames but does not expose a file picker. This is useful in restricted environments.

### 5.4 Diagnostic mode

A technical screen exposes camera format, decode rate, frame hold time, QR version, payload size, frame loss, retransmission, block completion, and cryptographic session status. Diagnostic exports must redact filenames and payload data by default.

## 6. Primary quality goals

1. **Correctness before speed.** A completed file must be byte-identical.
2. **Recoverability.** Camera loss, dropped QR frames, duplicates, and reordering are normal channel behavior.
3. **Security by default.** File content is not placed into visible QR symbols as plaintext after handshake.
4. **Bounded resources.** Large files are streamed; queues are bounded; stale camera frames are dropped.
5. **Observable behavior.** The user sees link quality and corrective guidance.
6. **Replaceable native dependencies.** Camera and barcode engines are behind traits.
7. **No hidden network dependency.** Pairing and transfer remain functional in an air-gapped environment.

## 7. Explicit non-goals for the first production release

- remote transfer over the internet;
- mobile phone support;
- screen sharing or remote control;
- arbitrary live video streaming;
- covert or invisible optical communication;
- background unattended transfer without visible user consent;
- operating across a large room;
- defeating organizational data-loss-prevention policies;
- claiming compliance with a regulated security standard without an external audit.

## 8. Release performance targets

Targets are measured after calibration on the certified Windows test matrix.

| Metric | Required release gate |
|---|---:|
| Pairing completion | ≤ 15 seconds under certified conditions |
| Decode success rate after adaptation | ≥ 95% over a 60-second steady window |
| File correctness | 100% SHA-256 match in all successful sessions |
| Recovery after 10-second obstruction | transfer continues without restart |
| Memory for 1 GiB file | ≤ 350 MiB working set, excluding OS/WebView variability |
| UI responsiveness | no task longer than 50 ms on the UI thread |
| Crash-free repeated transfer test | 100 consecutive sessions |
| Minimum release throughput | ≥ 3 KiB/s sustained in standard-QR compatibility mode on the certified baseline setup |
| Stretch throughput | ≥ 10 KiB/s sustained after adaptive profile tuning; not a release blocker |

The protocol does not promise a single universal speed because camera exposure, optics, focus, display scaling, and QR density vary materially.

## 9. Development order

The project must be built in this order:

1. deterministic frame codec and test vectors;
2. virtual lossy optical channel;
3. one-way camera/display link;
4. reverse control channel and simultaneous handshake;
5. encryption, transcript confirmation, and user SAS verification;
6. streaming file transfer and atomic storage;
7. compression, RaptorQ, fairness, and adaptive control;
8. interruption recovery and transfer journal;
9. full UI, installer, compatibility matrix, and release hardening;
10. optional high-speed codec research.

Camera work must not begin before the binary protocol can round-trip under property tests and fuzzing.

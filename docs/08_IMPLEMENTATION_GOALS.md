# 08. Sequential Implementation Goals

## 1. Execution rule

Complete goals in order. A later goal may begin only after the previous goal's automated exit gate passes. Each goal should produce one reviewable pull request or a small series of tightly related pull requests.

## Goal 0 — Repository and deterministic build

### Objective

Create the workspace, lock toolchains, establish CI, and prove all empty components compile.

### Tasks

- create repository layout from `README.md`;
- add Rust 1.97.0 toolchain file with `rustfmt` and `clippy`;
- configure Rust 2024 edition workspace;
- create React + TypeScript + Tauri 2 shell;
- add `justfile` or equivalent commands;
- configure `cargo fmt`, `cargo clippy`, unit tests, frontend lint/typecheck;
- configure `cargo deny` and dependency audit;
- add license and third-party notice policy;
- add baseline GitHub Actions for Windows and Linux core-crate checks;
- add a minimal app window showing build/version information;
- prohibit network origins in CSP.

### Deliverables

- compiling workspace;
- committed Cargo and pnpm lockfiles;
- CI badge/status;
- `docs/BUILDING.md` generated from operations document;
- initial dependency inventory.

### Exit gate

```text
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
pnpm lint
pnpm typecheck
pnpm tauri build --debug
cargo deny check
```

All pass on Windows development machine and CI-supported core target.

---

## Goal 1 — OTX frame codec and virtual channel

### Objective

Implement the protocol header, frame parser, deterministic CBOR payloads, CRC validation, and a lossy virtual optical channel. No camera or Tauri integration.

### Tasks

- implement all fixed header fields and enums;
- implement checked serializer/parser;
- create `FrameBuilder` and `ParsedFrame`;
- implement CRC-32 validation;
- implement deterministic HELLO payload encoding;
- implement maximum-size enforcement;
- add protocol test vectors;
- add property tests for arbitrary valid frames;
- fuzz parser with arbitrary bytes;
- implement virtual channel with drop/duplicate/corrupt/reorder/delay controls;
- implement fake clock;
- create CLI commands `frame encode`, `frame decode`, and `channel simulate`.

### Exit gate

- committed vectors round-trip byte-for-byte;
- parser never panics under at least 10 million fuzz-generated cases or the configured CI fuzz duration;
- virtual channel test transfers 1 MiB of synthetic direct symbols under 15% drop, 10% duplicate, and reorder window 20;
- malformed length arithmetic has dedicated tests.

---

## Goal 2 — Standard QR laboratory and one-way optical link

### Objective

Encode OTX frames as QR images, decode camera frames, and transfer an incrementing counter from one laptop to another.

### Tasks

- integrate official ZXing-C++ Rust wrapper with bundled core;
- implement `OpticalCodec` and reviewed QR profiles;
- build `frame-lab` to generate PNG/GIF sequences and decode image directories;
- integrate Nokhwa behind `CameraBackend`;
- create `camera-probe` enumeration and format test;
- implement capture, bounded queues, grayscale/ROI pipeline, two decode workers;
- implement pixel-perfect QR display surface;
- display counter frames at configurable hold time;
- receiver shows latest authenticated-by-CRC counter and loss metrics;
- no cryptography yet; test data must be explicitly labeled insecure laboratory mode.

### Exit gate

- two laptops exchange at least 10,000 unique one-way frames over 30 minutes without process crash;
- stale capture queue never exceeds configured bound;
- counter gaps, duplicates, and decode rate are measured;
- a 10-second obstruction recovers automatically;
- QR self-test verifies every configured maximum payload can be encoded and decoded from a pristine image.

---

## Goal 3 — Duplex handshake and control link

### Objective

Both laptops display and decode simultaneously, perform deterministic role election, and exchange control messages.

### Tasks

- implement session actor and states through provisional pairing;
- implement simultaneous HELLO and HELLO_ACK;
- derive session ID without crypto traffic keys yet or use placeholder transcript object only within this goal;
- implement ACK, KEEPALIVE, FLOW, replay window, and sequence allocation;
- create reverse-channel RTT and link quality metrics;
- implement scheduler priority classes;
- add calibration profile sweep and initial adaptive FPS controller;
- expose session snapshots to Tauri UI;
- implement pairing/alignment screen.

### Exit gate

- simultaneous start consistently elects opposite roles;
- bidirectional PING/ACK runs for one hour;
- control latency remains bounded during synthetic bulk-queue pressure;
- profile downgrade occurs under induced blur/loss and upgrade only after stability window;
- wrong-session frames are rejected.

---

## Goal 4 — Secure session establishment

### Objective

Add real ephemeral key agreement, transcript-bound key derivation, verification code, and encrypted frames.

### Tasks

- implement `otx-crypto` with X25519, HKDF-SHA-256, HMAC-SHA-256, ChaCha20-Poly1305;
- implement role-specific keys and nonce prefixes;
- implement SAS display and confirmation workflow;
- implement encrypted KEY_CONFIRM;
- authenticate every post-handshake frame with header as associated data;
- implement replay window tests;
- zeroize secret types where supported;
- redact logs;
- commit deterministic crypto vectors;
- add wrong-key, modified-header, modified-tag, replay, and nonce-exhaustion tests.

### Exit gate

- both laptops show the same six-digit code for every successful pairing;
- modifying any authenticated header or payload bit causes rejection;
- recorded encrypted frames cannot be replayed into a fresh session;
- no secret or plaintext appears in logs under test;
- security test suite passes under sanitizers where applicable.

---

## Goal 5 — Streaming one-file transfer without FEC

### Objective

Transfer a file using selective repeat and verified block checkpoints before adding RaptorQ.

### Tasks

- implement batch offer/accept and manifest;
- implement safe filename and destination policy;
- stream source file in fixed blocks and direct symbols;
- implement ACK bitmaps and retransmission scheduling;
- write incoming partial file;
- verify transformed and original SHA-256;
- atomically commit;
- implement pause, resume within active session, cancel, and storage errors;
- build transfer UI with verified progress;
- add integration tests with virtual channel.

### Exit gate

- 1 KiB, 1 MiB, 100 MiB, and sparse test files transfer correctly;
- 20% frame loss and 10% duplicates complete in virtual channel;
- destination disk-full simulation fails safely;
- path traversal corpus is rejected;
- a completed file is never exposed before digest verification.

---

## Goal 6 — Compression, RaptorQ, and multi-file batches

### Objective

Add production bulk-transfer efficiency.

### Tasks

- implement compression sampling and streaming Zstandard;
- implement transformed-stream hash;
- integrate `raptorq` adapter;
- define block-size and symbol-size negotiation;
- send systematic symbols first, then repair symbols according to feedback;
- cap active decoders and memory;
- support multiple files and batch acceptance;
- implement simultaneous direction fairness;
- add FEC metrics and mode switch for troubleshooting.

### Exit gate

- random incompressible, highly compressible, and mixed files verify correctly;
- RaptorQ recovers from configured symbol erasure rates;
- corrupted authenticated symbols are rejected before FEC;
- 100 MiB bidirectional exchange completes without starvation;
- memory remains within target for 1 GiB synthetic transfer.

---

## Goal 7 — Journaled recovery and session interruption

### Objective

Survive long optical interruption and process restart at verified block boundaries.

### Tasks

- implement versioned journal and atomic checkpoint writes;
- implement stale partial discovery/cleanup;
- implement resume offer/accept with fresh secure pairing;
- derive per-stream resume capabilities, store sender credentials through an OS-protected secret-store adapter, and bind resume to manifest/file state;
- reconcile completed blocks;
- handle source-file modification since journal creation;
- handle destination partial-file modification;
- implement link suspension/expiry UI.

### Exit gate

- kill receiver after multiple verified blocks, restart, re-pair, and resume;
- modified source or partial file causes safe refusal or restart;
- journals contain no session traffic keys, ephemeral private keys, or raw resume capabilities; protected resume credentials are referenced through the platform secret store;
- crash during journal replacement leaves either old or new valid journal;
- stale cleanup does not delete unrelated files.

---

## Goal 8 — Product UI and hardware hardening

### Objective

Complete the user experience and certified hardware behavior.

### Tasks

- implement all screens and settings;
- implement DPI-aware exact QR rendering;
- implement camera compatibility records and diagnostics export;
- add localization for Korean and English;
- implement display-sleep suppression;
- implement accessibility checks;
- test camera busy, privacy shutter, permission denial, hot unplug, and reopen;
- test 125/150/200% display scaling;
- tune adaptive controller on hardware matrix;
- add user-facing support guide.

### Exit gate

- usability acceptance scenarios pass;
- certified camera matrix recorded;
- all user-visible errors map to stable codes;
- accessibility audit has no critical issue;
- 100 consecutive pairing/transfer cycles complete on primary hardware pair.

---

## Goal 9 — Packaging, signing, release, and audit

### Objective

Produce a distributable, supportable Windows release.

### Tasks

- configure release installer and uninstall behavior;
- generate third-party notices;
- configure code signing process;
- create SBOM;
- verify default no-network operation with firewall capture;
- run dependency vulnerability and license checks;
- run fuzz, soak, stress, and failure-injection suites;
- document privacy, security limitations, and authorized-use policy;
- create release checklist and rollback plan;
- conduct external review when feasible.

### Exit gate

- clean Windows VM install, transfer, update-policy check, and uninstall pass;
- release artifacts are reproducible to documented tolerance;
- signatures verify;
- SBOM and notices are included;
- no unexpected network traffic occurs;
- all release criteria in README and test strategy pass.

---

## Goal 10 — Optional high-speed codec research

### Objective

Evaluate a specialized codec such as libcimbar without destabilizing standard QR mode.

### Tasks

- implement a separate codec adapter;
- verify MPL-2.0 file-level obligations;
- benchmark camera/display compatibility;
- preserve OTX framing and security envelope where possible;
- add explicit capability negotiation;
- keep compatibility mode always available;
- conduct independent fuzzing and native dependency review.

### Exit gate

The mode ships only if it demonstrates a material verified-throughput improvement, stable packaging, acceptable CPU use, and no regression to standard QR behavior.

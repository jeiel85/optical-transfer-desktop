# 17. Upstream Source Verification

## 1. Verification policy

This document records facts used to choose the initial technology stack. Version numbers are a planning baseline dated 2026-07-13 and must be rechecked when Goal 0 creates lockfiles. Rust 1.97.0 was released on 2026-07-09; Node.js 24 is the selected LTS line; pnpm 11 requires Node.js 22 or newer. The lockfile, not this document, becomes the build source of truth.

Only primary sources—official project documentation, official repositories, release notes, and package registries—should be used for dependency and compatibility decisions.

## 2. Verified baseline

| Component | Baseline decision | Verification target at Goal 0 | License expectation |
|---|---|---|---|
| Rust | 1.97.0 toolchain, edition 2024 | official Rust release/channel metadata | MIT OR Apache-2.0 |
| Tauri | major version 2 | official Tauri v2 docs and crates | MIT OR Apache-2.0 |
| Node.js | 24 LTS line | official Node release schedule/download metadata | MIT |
| pnpm | major version 11 | official pnpm release/docs | MIT |
| ZXing-C++ Rust wrapper | `zxing-cpp` 0.5.x planning baseline; native core v3.1.0 current at review | official `zxing-cpp` repository and crates.io | Apache-2.0 |
| Nokhwa | 0.10.11 planning baseline; initial camera adapter candidate | official repository/crates.io and Windows backend behavior | MIT OR Apache-2.0 |
| RaptorQ | `raptorq` 2.0.1 planning baseline | official repository/crates.io | Apache-2.0 |
| Zstandard | Rust binding around official zstd | official zstd and crate metadata | BSD-3-Clause / compatible binding license |
| ChaCha20-Poly1305 | RustCrypto crate | official RustCrypto repository/crates.io | MIT OR Apache-2.0 |
| X25519 | RustCrypto `x25519-dalek` | official repository/crates.io | BSD-3-Clause |
| SHA-256/HKDF/HMAC | RustCrypto crates | official repositories/crates.io | MIT OR Apache-2.0 |
| libcimbar | optional future codec only | official repository, build docs, MPL obligations | MPL-2.0 |

## 3. Important verified architectural facts

### Tauri

Tauri 2 provides a Rust backend and web frontend architecture. Commands are appropriate for deliberate request/response operations. Events and channels support backend-to-frontend communication; channels are preferred for ordered or streaming data. This supports the design decision to keep camera/protocol/crypto/file processing in Rust while exposing low-rate state snapshots to React.

### ZXing-C++

The official ZXing-C++ project includes QR encoding/decoding and an official Rust wrapper. The wrapper can bundle the native core, reducing reliance on a separately installed system library. Goal 0 must still verify compiler, CMake, Windows toolchain, static/dynamic linkage, and distribution notices.

### Nokhwa

Nokhwa is a cross-platform camera abstraction and is suitable as the first adapter candidate, not as an immutable architectural dependency. Camera support varies by OS/backend/device; the `CameraBackend` trait and a `camera-probe` tool are therefore mandatory. Windows Media Foundation fallback work remains an explicit risk.

### RaptorQ

The Rust `raptorq` project implements RaptorQ forward-error correction. OTX wraps it behind `FecFactory`; no RaptorQ-specific object is permitted in protocol/session/UI APIs. This allows replacement after interoperability, performance, or maintenance review.

### RustCrypto primitives

The chosen AEAD, X25519, HKDF, HMAC, SHA-256, random, and zeroization crates are building blocks, not a complete protocol. OTX must follow the construction in the security document, commit vectors, and receive security review. Library availability does not itself prove the composed protocol secure.

### Zstandard

Zstandard supports high-ratio, high-speed lossless compression and streaming APIs. Compression is opportunistic and sampled; already compressed data should not be expanded merely to satisfy a fixed pipeline.

### libcimbar

libcimbar is a high-density screen-to-camera codec with different operational and licensing characteristics from standard QR. It is intentionally postponed until the standard-QR product is correct and measured. MPL-2.0 file-level obligations must be reviewed before integration.

## 4. Prior-art repositories and how they may be used

| Project | Allowed use in this project |
|---|---|
| QRTransfer | behavioral reference for reverse QR acknowledgements; do not copy code unless licensing is independently established |
| TXQR | study protocol/Fountain-code concepts and MIT-licensed implementation where deliberate attribution and adaptation are documented |
| libcimbar | optional codec adapter subject to MPL review |
| other air-gapped QR demos | test ideas and UX comparison; do not inherit architecture blindly |

The project is a clean-room application, not a rename or UI shell around one of these repositories.

## 5. Goal 0 verification checklist

Before committing dependencies:

1. record exact crate/package versions and checksums in lockfiles;
2. inspect each direct dependency's repository and license files;
3. verify Windows x64 build from a clean machine;
4. verify whether native binaries are statically or dynamically linked;
5. generate a third-party notice draft;
6. run `cargo deny check licenses bans sources advisories`;
7. pin JavaScript dependencies and disable lifecycle scripts unless required/reviewed;
8. confirm Tauri capability/CSP configuration exposes no network or generic shell API;
9. document any transitive native runtime required by the installer;
10. create an ADR for any baseline substitution.

## 6. Claims that remain unverified until implementation

The following are targets or hypotheses, not current product facts:

- sustained throughput on arbitrary laptop pairs;
- camera control consistency across vendors;
- reliable simultaneous decoding while both displays update;
- exact RaptorQ overhead for the optical loss pattern;
- successful one-hour or 100 MiB transfer;
- support on macOS/Linux;
- security of the composed protocol before review;
- high-speed libcimbar integration.

Test reports must clearly distinguish measured results from goals.

## 7. Source URLs for maintainers

Raw URLs are stored here so maintainers can verify upstream state directly:

```text
https://www.rust-lang.org/tools/install
https://blog.rust-lang.org/releases/
https://v2.tauri.app/
https://github.com/tauri-apps/tauri
https://nodejs.org/en/about/previous-releases
https://pnpm.io/
https://github.com/zxing-cpp/zxing-cpp
https://crates.io/crates/zxing-cpp
https://github.com/l1npengtul/nokhwa
https://crates.io/crates/nokhwa
https://github.com/cberner/raptorq
https://crates.io/crates/raptorq
https://github.com/RustCrypto/AEADs/tree/master/chacha20poly1305
https://github.com/dalek-cryptography/x25519-dalek
https://github.com/facebook/zstd
https://github.com/sz3/libcimbar
https://github.com/divan/txqr
https://github.com/tony-xlh/QRTransfer
```

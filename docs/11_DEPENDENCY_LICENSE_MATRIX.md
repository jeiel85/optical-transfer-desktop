# 11. Dependency and License Matrix

## 1. Policy

This matrix identifies planned direct dependencies. The actual locked dependency graph is the source of truth and must be regenerated in Goal 0 and each release. This document is not legal advice.

Preferred licenses:

- MIT;
- Apache-2.0;
- BSD-2-Clause or BSD-3-Clause;
- compatible dual licensing.

Copyleft or source-disclosure obligations require explicit review and isolation.

## 2. Planned direct dependencies

| Component | Purpose | Planned integration | Upstream license | Decision |
|---|---|---|---|---|
| Rust | core language/toolchain | pinned toolchain | project-specific open-source licenses | approved |
| Tauri 2 | desktop shell and IPC | application shell | MIT or Apache-2.0 | approved |
| React + TypeScript | frontend | packaged local UI | MIT | approved |
| ZXing-C++ | QR read/write | official Rust wrapper, bundled native core | Apache-2.0 | approved |
| Nokhwa | camera capture | isolated adapter | MIT or Apache-2.0 | approved with hardware gate |
| `raptorq` | RaptorQ RFC 6330 FEC | isolated adapter | Apache-2.0 | approved |
| Zstandard | compression | Rust binding/reference native code as resolved | BSD/GPL dual upstream; select BSD-compatible path | approved with notices |
| RustCrypto ChaCha20Poly1305 | AEAD | pure Rust crypto crate | MIT or Apache-2.0 | approved |
| `x25519-dalek` | key agreement | pure Rust | BSD-3-Clause | approved |
| RustCrypto HKDF/HMAC/SHA2 | key schedule/digests | pure Rust | MIT or Apache-2.0 | approved |
| `serde` / `ciborium` | serialization | deterministic bounded payloads (incl. `TransferJournalV1` CBOR) | MIT or Apache-2.0 (`ciborium` Apache-2.0) | approved 2026-07-13, locked at serde 1.0.228 / ciborium 0.2.2 |
| `tokio` | async orchestration | backend actors and I/O, storage/journal async traits | MIT | approved 2026-07-13, locked at 1.52.3 |
| `tracing` | structured logging | redacted local logs | MIT | approved |
| `uuid` | batch/stream IDs | random UUIDs | MIT or Apache-2.0 | approved 2026-07-13, locked at 1.23.5 |
| `image` | image buffers/fixtures | QR/camera test and preview | verify locked graph | approved after lock review |
| `proptest` | property testing | development only | verify locked version | dev approved |
| `cargo-fuzz` / libFuzzer | fuzzing | development/CI | toolchain licenses | dev approved |
| `cargo-deny` | license/source policy | CI tool | MIT or Apache-2.0 | dev approved |
| `sha2` (RustCrypto) | file/journal digests and fingerprints | pure Rust | MIT or Apache-2.0 | approved 2026-07-13, locked at 0.11.0 |
| `hmac` (RustCrypto) | per-stream resume capability derivation (docs/03 §16.1) | pure Rust | MIT or Apache-2.0 | approved 2026-07-13, locked at 0.13.0 |
| `thiserror` | typed library errors (docs/14 §2.3) | zero-boilerplate error enums | MIT or Apache-2.0 | approved 2026-07-13, locked at 2.0.18 |
| `async-trait` | dyn-compatible async traits matching docs/06 §11 and docs/15 §5/§8 signatures | proc-macro | MIT or Apache-2.0 | approved 2026-07-13, locked at 0.1.89 |
| `windows` (microsoft/windows-rs) | Windows DPAPI (`CryptProtectData`/`CryptUnprotectData`) for `ResumeSecretStore`, `cfg(windows)` only | isolated adapter, one audited `unsafe` module in `otx-storage` | MIT or Apache-2.0 | approved 2026-07-13, locked at 0.62.2 |
| `tempfile` | test-only temp directories for storage/journal tests | development only | MIT or Apache-2.0 | dev approved 2026-07-13, locked at 3.27.0 |
| `zeroize` (RustCrypto) | zero resume-capability and decrypted-secret bytes on drop (`docs/05` §9) | pure Rust | MIT or Apache-2.0 | approved 2026-07-13, locked at 1.9.0 |

## 3. Prior-art repositories

| Repository | Use in this project | License concern |
|---|---|---|
| QRTransfer | behavioral reference for reverse ACK concept; no code copy | repository licensing and commercial Dynamsoft dependency make it unsuitable as base |
| TXQR | protocol prior art and fountain-code concept | MIT; code reuse still requires attribution and deliberate decision |
| libcimbar | optional future codec dependency | MPL-2.0 file-level obligations; isolate adapter and modifications |
| Airgapped QR Transfer | workflow reference only | MIT, but not needed as code dependency |

The project is a clean-room implementation. Developers must not paste code from unapproved repositories into the new repository.

## 4. ZXing-C++ integration

The official repository provides a Rust wrapper and supports a `bundled` feature that compiles and statically links an up-to-date native core. Planned dependency form:

```toml
zxing-cpp = { version = "0.5.2", features = ["bundled", "image"] }
```

The exact version is revalidated during Goal 0. Include Apache-2.0 notices and any bundled writer-backend notices generated from the actual package.

## 5. Camera dependency gate

Nokhwa is approved only behind `otx-camera`. Release approval requires:

- exact license scan;
- Windows backend build;
- camera release/reopen tests;
- stable camera enumeration behavior assessment;
- hot unplug handling;
- no unexpected network dependency;
- fallback plan for incompatible cameras.

The adapter boundary exists because camera crates may change or expose platform-specific bugs.

## 6. RaptorQ dependency gate

The planned `raptorq` crate implements RFC 6330 and is Apache-2.0 licensed. Release validation requires:

- deterministic vectors for selected version;
- bounds on symbol size and source-block size;
- memory and CPU benchmark;
- malformed configuration rejection;
- no use on unauthenticated symbols.

## 7. Zstandard path

The upstream reference implementation is dual licensed BSD or GPLv2. Distribution must follow the BSD-compatible option and include its license text. The selected Rust binding and any bundled native source must be captured by automated notices.

## 8. Optional libcimbar mode

libcimbar is MPL-2.0. If integrated:

- keep it in a dedicated crate/native directory;
- preserve MPL notices;
- make source for modified MPL-covered files available as required;
- do not copy its source into unrelated proprietary files;
- review transitive dependencies such as fountain-code and compression components;
- document that standard QR mode does not depend on this optional feature.

## 9. Prohibited dependencies without review

- commercial barcode SDKs;
- analytics, ad, attribution, telemetry, or remote-config SDKs;
- GPL/AGPL components linked into the default application without explicit legal/product decision;
- unmaintained crypto implementations;
- crates with unknown provenance or missing license;
- dependencies that initiate network calls during normal transfer;
- auto-update libraries enabled without a separate privacy/security review.

## 10. CI enforcement

`cargo-deny` configuration must:

- allow the approved license set;
- deny unknown or unlicensed packages;
- deny duplicate versions where they create security/native-size risk, with reviewed exceptions;
- deny git dependencies in stable releases unless pinned and approved;
- check advisories;
- check source registries.

Frontend dependencies require equivalent license and vulnerability inventory.

## 11. Third-party notices output

Release package includes:

```text
THIRD_PARTY_NOTICES.txt
licenses/
  Apache-2.0.txt
  MIT.txt
  BSD-2-Clause.txt
  BSD-3-Clause.txt
  MPL-2.0.txt        # only if optional codec included
SBOM.spdx.json
```

Notices are generated from lockfiles and then reviewed. Do not rely solely on this planning matrix.

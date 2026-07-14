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
| Nokhwa | camera capture | isolated adapter (`otx-camera`, `input-msmf` + `camera-sync-impl` features) | Apache-2.0 (`nokhwa`/`nokhwa-core`/`nokhwa-bindings-windows`) | approved with hardware gate 2026-07-14, locked at nokhwa 0.10.11 / nokhwa-core 0.1.9 / nokhwa-bindings-windows 0.4.6 |
| `raptorq` | RaptorQ RFC 6330 FEC | isolated adapter (`otx-fec`) | Apache-2.0 | approved 2026-07-14, locked at 2.0.1 |
| Zstandard | compression | `zstd` Rust binding (MIT) statically linking the vendored native library via `zstd-sys` | native library vendored under `zstd-sys` selects the BSD-2-Clause path (`LICENSE`/`LICENSE.BSD-3-Clause` alongside the dual-licensed upstream `COPYING`); binding crates `zstd`/`zstd-safe`/`zstd-sys` are MIT or Apache-2.0 | approved 2026-07-14, locked at zstd 0.13.3 / zstd-safe 7.2.4 / zstd-sys 2.0.16+zstd.1.5.7 |
| RustCrypto ChaCha20Poly1305 | AEAD frame sealing/opening (docs/03 §4, Goal 4) | pure Rust crypto crate | MIT or Apache-2.0 | approved 2026-07-14, locked at chacha20poly1305 0.11.0 |
| `x25519-dalek` | ephemeral key agreement (docs/03 §7.4, Goal 4) | pure Rust, `zeroize` + `static_secrets` features | BSD-3-Clause | approved 2026-07-14, locked at 3.0.0 (curve25519-dalek 5.0.0) |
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
| `hmac` (RustCrypto) | per-stream resume capability derivation (docs/03 §16.1); SAS computation (docs/03 §7.5, Goal 4) | pure Rust | MIT or Apache-2.0 | approved 2026-07-13, locked at 0.13.0 |
| `hkdf` (RustCrypto) | HKDF-SHA-256 key schedule (docs/03 §7.4, Goal 4) | pure Rust | MIT or Apache-2.0 | approved 2026-07-14, locked at 0.13.0 |
| `thiserror` | typed library errors (docs/14 §2.3) | zero-boilerplate error enums | MIT or Apache-2.0 | approved 2026-07-13, locked at 2.0.18 |
| `async-trait` | dyn-compatible async traits matching docs/06 §11 and docs/15 §5/§8 signatures | proc-macro | MIT or Apache-2.0 | approved 2026-07-13, locked at 0.1.89 |
| `windows` (microsoft/windows-rs) | Windows DPAPI (`CryptProtectData`/`CryptUnprotectData`) for `ResumeSecretStore`, `cfg(windows)` only; also Win32 `SetThreadExecutionState` (`Win32_System_Power`) for `otx-platform`'s `DisplaySleepGuard` display/system-sleep suppression (docs/08 Goal 8), `cfg(windows)` only | isolated adapter, one audited `unsafe` module each in `otx-storage` and `otx-platform` | MIT or Apache-2.0 | approved 2026-07-13, locked at 0.62.2 |
| `tempfile` | test-only temp directories for storage/journal tests | development only | MIT or Apache-2.0 | dev approved 2026-07-13, locked at 3.27.0 |
| `zeroize` (RustCrypto) | zero resume-capability and decrypted-secret bytes on drop (`docs/05` §9) | pure Rust | MIT or Apache-2.0 | approved 2026-07-13, locked at 1.9.0 |
| `crc32fast` | OTX/1 header/frame CRC-32 (docs/03 §3, matches the IEEE/zlib polynomial used by `test-vectors/generate_vectors.py`) | pure Rust | MIT or Apache-2.0 | approved 2026-07-13, locked at 1.5.0 |
| `rand` / `rand_chacha` | seeded, deterministic fault injection in the Goal 1 virtual optical channel (docs/09 §6) | pure Rust | MIT or Apache-2.0 | approved 2026-07-13, locked at 0.10.2 / 0.10.0 |
| `proptest` | property tests for frame round-trip (docs/09 §4) | development only | MIT or Apache-2.0 | dev approved 2026-07-13, locked at 1.11.0 |
| `clap` | `otx-cli` subcommands (`frame encode`/`frame decode`/`channel simulate`, docs/08 Goal 1) | derive macros | MIT or Apache-2.0 | approved 2026-07-13, locked at 4.6.1 |
| `serde_json` | test-only parsing of `test-vectors/*.json` | development only | MIT or Apache-2.0 | dev approved 2026-07-13, locked at 1.0.150 |
| `minifb` | live QR display window for `tools/otx-transfer-demo`'s optical-hybrid transport (dev/demo tool only, not the shipped `apps/desktop` product) | isolated to `tools/otx-transfer-demo` | MIT | dev approved 2026-07-14, locked at 0.28.0 |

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

The `raptorq` crate (2.0.1) implements RFC 6330 and is Apache-2.0 licensed. Release validation requires:

- deterministic vectors for selected version — satisfied: `otx-fec`'s `raptorq_adapter` round-trip tests re-encode/decode fixed inputs deterministically (RaptorQ's own tuple generator is a seeded pseudo-random function per RFC 6330 §5.3.5.4, not true randomness);
- bounds on symbol size and source-block size — satisfied: `RaptorQEncoder`/`RaptorQDecoder` reject `symbol_size == 0` and any source-block symbol count above RFC 6330's `K'_max = 56403` before constructing a `raptorq::ObjectTransmissionInformation`;
- memory and CPU benchmark — pending (Goal 6 final audit; requires a 1 GiB synthetic-transfer measurement);
- malformed configuration rejection — satisfied: zero symbol size, empty block, oversized source-block count, and inconsistent logical length all return `FecError::InvalidConfig` instead of panicking; a 5,000-case property test additionally confirms the decoder never panics on arbitrary encoding-symbol IDs or payload lengths;
- no use on unauthenticated symbols — architectural requirement on the caller: `otx-fec` has no knowledge of sessions or authentication by design (clean separation of concerns), so this is satisfied only once `otx-transfer` wires FEC symbols to arrive strictly after the Goal 4 AEAD `open()` call (pending Goal 6 integration).

## 7. Zstandard path

The upstream reference implementation is dual licensed BSD or GPLv2. Distribution must follow the BSD-compatible option and include its license text. Selected: the `zstd` crate (0.13.3) binding, which statically links the native library vendored by `zstd-sys` (2.0.16+zstd.1.5.7); `zstd-sys` ships both the BSD-2-Clause `LICENSE`/`LICENSE.BSD-3-Clause` and the dual-licensed upstream `COPYING`, and selecting the BSD path means only the BSD license text needs to accompany distribution. The selected Rust binding and any bundled native source must be captured by automated notices (`cargo-deny`'s license/notice output, `docs/11` §11).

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

Reviewed advisory exception: `RUSTSEC-2024-0436` (`paste`, unmaintained, no vulnerability) is
ignored in `deny.toml`, pulled in transitively by both `nokhwa` and `zxing-cpp`, each already
isolated behind its own adapter crate (`otx-camera`, `otx-codec-qr`); no safe upgrade exists per
the advisory itself. Revisit if either upstream crate drops the dependency or a fork becomes the
maintained successor.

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

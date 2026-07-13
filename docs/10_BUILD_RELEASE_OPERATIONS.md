# 10. Build, Release, and Operations

## 1. Baseline toolchain

The design baseline is:

- Rust 1.97.0, edition 2024;
- Tauri 2;
- Node.js 24 LTS;
- pnpm 11;
- MSVC toolchain on Windows;
- CMake available for bundled ZXing-C++ build;
- Windows SDK and WebView2 runtime as required by Tauri/native dependencies.

Exact dependency versions are locked in `Cargo.lock` and `pnpm-lock.yaml`. Dependabot or Renovate updates are reviewed, not auto-merged into releases.

## 2. Toolchain files

`rust-toolchain.toml`:

```toml
[toolchain]
channel = "1.97.0"
profile = "minimal"
components = ["rustfmt", "clippy"]
targets = ["x86_64-pc-windows-msvc"]
```

`package.json` must include an exact `packageManager` field, for example `pnpm@11.x.y`, resolved during Goal 0.

## 3. Developer prerequisites on Windows

- Visual Studio Build Tools with Desktop development with C++;
- Windows 10/11 SDK;
- Rustup toolchain;
- Node.js 24 LTS;
- pnpm 11;
- CMake and Ninja;
- WebView2 runtime;
- Git.

Optional:

- LLVM tools for sanitizer/fuzz builds;
- cargo-fuzz;
- cargo-deny;
- cargo-audit;
- just command runner.

## 4. Standard commands

```text
just bootstrap      install frontend dependencies and validate tools
just fmt            Rust and frontend formatting
just lint           clippy, eslint, typecheck
just test           unit and integration tests
just test-protocol  protocol vectors and virtual-channel tests
just test-optical   local hardware optical test runner
just fuzz-smoke     bounded fuzz smoke run
just dev            launch Tauri development app
just build          debug build
just release        production bundle
just notices        generate third-party notices
just sbom           generate SBOM
just verify-release validate signatures, hashes, and package contents
```

Commands must be documented and usable in PowerShell. Shell scripts need Windows alternatives or a cross-platform runner.

## 5. Build profiles

### Development

- debug symbols;
- console logging;
- optional WebView developer tools;
- unsafe protocol trace feature available only by explicit compilation;
- test camera and virtual channel controls.

### Production

- optimized Rust and frontend assets;
- panic strategy selected deliberately; `unwind` is preferred where recovery/logging is useful unless native constraints dictate otherwise;
- developer tools disabled;
- no unsafe protocol payload trace;
- CSP restricted to packaged local assets;
- default log level INFO with redaction;
- signed installer and executable for public distribution.

### Hardened offline distribution

Optional separate distribution:

- updater omitted;
- no network-capable optional dependencies enabled;
- fixed dependency set;
- offline documentation and notices included;
- reproducible build instructions;
- administrator deployment policy support.

## 6. Feature flags

Rust features should be explicit:

```text
default = ["camera-nokhwa", "codec-qr", "fec-raptorq"]
camera-nokhwa
camera-opencv-fallback
codec-qr
codec-cimbar-experimental
fec-raptorq
update-enabled
protocol-trace-unsafe
```

Rules:

- `protocol-trace-unsafe` cannot be enabled in official production workflows;
- `update-enabled` is independent of transfer core;
- experimental codecs do not become default silently;
- CI builds key supported feature combinations.

## 7. CI workflows

### `ci-core.yml`

Runs on every PR:

- format;
- clippy with warnings denied;
- workspace unit and integration tests;
- protocol vectors;
- frontend lint/typecheck/test;
- license/source policy;
- dependency advisory scan.

### `ci-windows.yml`

Runs on every PR or required branch:

- install native prerequisites;
- compile ZXing-C++ bundled wrapper;
- compile Nokhwa camera backend;
- build Tauri debug bundle;
- run non-hardware adapter tests;
- upload build logs on failure.

### `ci-fuzz.yml`

Scheduled:

- frame parser;
- CBOR payload parsers;
- filename and journal parsers;
- retain new crash corpus as secured artifacts.

### `ci-release.yml`

Manual protected trigger on signed tag:

- clean checkout;
- verify lockfiles;
- build release artifacts;
- generate notices and SBOM;
- sign executable/installer;
- generate SHA-256 checksums;
- run package verification;
- publish draft release for approval.

## 8. Dependency update policy

- patch updates: automated PR, full CI, human merge;
- minor updates: review changelog and native build behavior;
- major updates: architecture review and ADR if API/security behavior changes;
- cryptographic and barcode updates: run test vectors and hardware optical regression;
- camera dependency updates: run camera compatibility matrix;
- urgent security advisory: assess exploitability, patch branch, release notes without overstating risk.

## 9. License and notices

- application code should use a permissive license selected before public repository creation, recommended Apache-2.0 OR MIT;
- generate `THIRD_PARTY_NOTICES.txt` from actual locked dependencies;
- preserve required notices for bundled native libraries;
- MPL-2.0 code, if later integrated, remains isolated and obligations are reviewed file-by-file;
- do not copy code from repositories without a clear compatible license.

## 10. Installer behavior

Windows installer requirements:

- per-user installation by default unless an administrator deployment is deliberately provided;
- no driver installation;
- no auto-start by default;
- no network firewall rule;
- camera permission guidance;
- application data and logs under standard user directories;
- uninstaller asks whether to retain settings and partial transfers or documents the policy clearly;
- installer version maps to application SemVer, not protocol version.

## 11. Code signing

Public release should sign:

- main executable;
- native bundled libraries where applicable;
- installer package;
- update metadata if updater is enabled.

Private keys must be held outside source control and CI logs. Use protected environment secrets or a signing service. Release build jobs must have least-privilege access.

## 12. Versioning

Application: SemVer.

```text
MAJOR: incompatible user data/settings or major product changes
MINOR: backward-compatible features
PATCH: fixes and dependency updates
```

Protocol version is negotiated independently. A new app may support multiple protocol versions.

## 13. Release channels

- `dev`: local/untrusted builds;
- `preview`: testers, diagnostic features, no stability promise;
- `stable`: signed, tested, migration policy;
- optional `offline`: stable without updater/network feature.

Do not mix preview and stable update feeds.

## 14. Operational data locations

Use Tauri/OS path resolution; do not hard-code usernames.

Logical layout:

```text
AppConfig/
  settings.json
AppLocalData/
  transfers/
  cache/
  support/
AppLogs/
  optical-transfer.log
```

Log rotation defaults:

- 7 days;
- maximum 50 MiB total;
- no payloads;
- user can clear logs.

## 15. Crash behavior

- install a panic hook that emits a redacted correlation ID and local crash record;
- never attempt to continue a cryptographic session after an unrecovered panic in core logic;
- on next start, detect partial journals and offer recovery/cleanup;
- do not automatically upload crash reports;
- support bundle export is user initiated.

## 16. Update behavior

Default offline build: no update checks.

If an update-enabled build exists:

- user controls update policy;
- no update check during pairing or transfer;
- signed metadata and packages;
- failure does not affect offline transfer;
- update endpoint and privacy impact documented;
- update feature can be omitted at compile time.

## 17. Release checklist

1. Freeze protocol changes.
2. Update app version and changelog.
3. Regenerate protocol vectors if intentionally changed.
4. Run full CI and hardware matrix.
5. Run no-network verification.
6. Resolve or explicitly accept risk-register items.
7. Generate notices and SBOM.
8. Build and sign artifacts.
9. Test clean VM install/transfer/uninstall.
10. Verify checksums and signatures.
11. Create release notes with known limitations.
12. Publish only after manual approval.

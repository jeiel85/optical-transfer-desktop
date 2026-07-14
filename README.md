# Optical Transfer Desktop — Implementation-Ready Design Bundle

> Working title: **Optical Transfer Desktop (OTD)**  
> Protocol name: **OTX/1**  
> Document baseline: **2026-07-13**  
> Primary target: **Windows 11 x64**, followed by macOS and Linux

## 1. What this bundle defines

This bundle specifies a desktop application that transfers files between two computers using only:

- each computer's display as an optical transmitter;
- each computer's camera as an optical receiver;
- rapidly changing QR frames;
- a bidirectional acknowledgement/control channel;
- optional RaptorQ forward-error correction;
- end-to-end authenticated encryption.

No Wi-Fi, Bluetooth, NFC, USB data cable, account, server, analytics, advertisement SDK, or cloud service is required for transfer.

The application is not a fork of QRTransfer, TXQR, or libcimbar. It is a clean-room implementation that uses permissively licensed libraries as components and takes protocol inspiration from prior art.

## 2. Final product definition

The production application shall support:

1. **Duplex optical pairing** between two laptops facing each other.
2. **One-way and simultaneous two-way file transfer**.
3. **Adaptive QR size, payload size, and frame rate** based on camera decoding quality.
4. **Pause, resume, cancel, and recovery** after temporary camera obstruction.
5. **Encrypted sessions** with a six-digit short authentication string shown on both devices.
6. **Streaming file processing** without loading the entire file into memory.
7. **SHA-256 verification** before a received file is committed.
8. **Standard QR compatibility mode** and a future high-speed codec plug-in point.
9. **Fully offline operation**, including offline installer and dependency notices.
10. **No network permission in normal operation**. Update checking is a separately compiled or explicitly enabled feature.

## 3. Start here

Read the documents in this order:

| Order | Document | Purpose |
|---:|---|---|
| 1 | `docs/00_EXECUTIVE_SUMMARY.md` | Scope, final decisions, and non-goals |
| 2 | `docs/01_PRODUCT_REQUIREMENTS.md` | User-visible requirements and acceptance criteria |
| 3 | `docs/02_SYSTEM_ARCHITECTURE.md` | Workspace, modules, threads, and data flow |
| 4 | `docs/03_PROTOCOL_SPECIFICATION.md` | Normative OTX/1 wire protocol |
| 5 | `docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` | Capture, ROI tracking, decoding, and calibration |
| 6 | `docs/05_SECURITY_THREAT_MODEL.md` | Cryptographic construction and attack analysis |
| 7 | `docs/06_STATE_MACHINES_AND_DATA_MODEL.md` | Session and transfer state machines |
| 8 | `docs/07_UI_UX_SPECIFICATION.md` | Screens, interactions, and error messages |
| 9 | `docs/08_IMPLEMENTATION_GOALS.md` | Sequential coding goals and exit gates |
| 10 | `docs/09_TEST_STRATEGY.md` | Unit, integration, optical, fuzz, and release tests |
| 11 | `docs/10_BUILD_RELEASE_OPERATIONS.md` | Toolchain, CI, packaging, signing, and releases |
| 12 | `docs/11_DEPENDENCY_LICENSE_MATRIX.md` | Approved components and license obligations |
| 13 | `docs/12_PERFORMANCE_TUNING.md` | Metrics, adaptive controller, and target performance |
| 14 | `docs/13_RISK_REGISTER.md` | Technical and product risks with mitigations |
| 15 | `docs/14_CODING_STANDARDS.md` | Rust, TypeScript, error, logging, and review rules |
| 16 | `docs/15_API_CONTRACTS.md` | Rust traits, Tauri commands, events, and schemas |
| 17 | `docs/16_AI_CODING_PLAYBOOK.md` | Goal-by-goal prompts and review checkpoints |
| 18 | `docs/17_SOURCE_VERIFICATION.md` | Verified upstream sources and assumptions |
| 19 | `docs/18_IMPLEMENTATION_CHECKLIST_KO.md` | Korean ticket-level implementation checklist |
| 20 | `docs/19_PAYLOAD_SCHEMAS.md` | Exact frame-payload CBOR/binary schemas and enum registries |
| 21 | `docs/20_USER_SUPPORT_GUIDE.md` | End-user pairing/transfer walkthrough and error-code reference |

Architecture decisions are under `docs/adr/`. Starter files are under `starter/`.

## 4. Repository layout to create

```text
optical-transfer-desktop/
├─ apps/
│  ├─ desktop-ui/                  # React + TypeScript UI
│  └─ desktop/                     # Tauri shell
│     └─ src-tauri/
├─ crates/
│  ├─ otx-protocol/                # frame encoding/decoding, constants
│  ├─ otx-session/                 # handshake and session orchestration
│  ├─ otx-transfer/                # file manifests, streams, retries
│  ├─ otx-crypto/                  # key exchange, HKDF, AEAD, SAS
│  ├─ otx-codec/                   # codec traits
│  ├─ otx-codec-qr/                # ZXing-C++ QR implementation
│  ├─ otx-camera/                  # camera abstraction and Nokhwa backend
│  ├─ otx-fec/                     # RaptorQ adapter
│  ├─ otx-storage/                 # temp files, atomic commit, resume data
│  ├─ otx-observability/           # metrics and structured logging
│  └─ otx-testkit/                 # virtual optical channel and fixtures
├─ tools/
│  ├─ otx-cli/                     # protocol and transfer diagnostics
│  ├─ frame-lab/                   # QR frame generator/decoder laboratory
│  └─ camera-probe/                # device and format compatibility probe
├─ docs/
├─ schemas/
├─ test-vectors/
├─ .github/workflows/
├─ Cargo.toml
├─ rust-toolchain.toml
├─ package.json
├─ pnpm-workspace.yaml
└─ LICENSE
```

## 5. First implementation command sequence

Use the supplied starter instead of recreating fourteen crates by hand. Exact third-party versions
and both lockfiles are produced during Goal 0 after official-source verification.

```powershell
$Source = "D:\Downloads\optical-transfer-design-bundle"
$Target = "D:\Project\optical-transfer-desktop"

New-Item -ItemType Directory -Force $Target | Out-Null
Copy-Item -Recurse "$Source\starter\*" $Target
Copy-Item -Recurse "$Source\docs" $Target
Copy-Item -Recurse "$Source\schemas" $Target
Copy-Item -Recurse "$Source\test-vectors" $Target
Copy-Item -Recurse "$Source\prompts" $Target
Copy-Item -Recurse "$Source\backlog" $Target

Set-Location $Target
git init
cargo check --workspace
powershell -ExecutionPolicy Bypass -File .\scripts\prepare-tauri.ps1
```

Then execute `prompts/GOAL_00.md`. The preparation helper intentionally does not embed a Tauri
generator command: Goal 0 must use the current official Tauri 2 template, pin the resulting versions,
and commit `Cargo.lock` and `pnpm-lock.yaml`. Before camera code, complete the virtual optical channel
and protocol conformance tests. The first camera-dependent work is Goal 2.

## 6. Bundle validation

Before implementation, read `VALIDATION_REPORT.md`. The bundle validator checks document inventory,
JSON/JSON Schema/TOML/YAML syntax, backlog dependencies, frame registries, deterministic OTX test
vectors, CRCs, and AEAD acceptance/rejection behavior. `MANIFEST.sha256` provides a checksum for each
file in this bundle.

Run the structural/vector validator with:

```powershell
python .\bundle-tools\validate_bundle.py
```

This does **not** replace Goal 0 compilation, native dependency linking, installer validation, or the
physical two-laptop camera test matrix.

## 7. Definition of done

The project is release-ready only when all of the following are true:

- two ordinary Windows 11 laptops can pair without a network;
- a 100 MiB file transfers successfully in the supported physical setup;
- temporary obstruction of either camera for 10 seconds does not corrupt the transfer;
- received bytes match the sender's SHA-256 digest;
- a recorded session cannot reveal plaintext without the session key;
- malformed QR frames do not panic the process;
- cancellation removes sensitive temporary plaintext and partial output according to policy;
- installer, uninstaller, license notices, logs, crash behavior, and update policy are documented;
- all release gates in `docs/08_IMPLEMENTATION_GOALS.md` pass.

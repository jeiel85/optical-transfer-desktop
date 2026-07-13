# 16. AI Coding Playbook

## 1. Intended use

This playbook is written for an agentic coding model implementing the project goal by goal. It prevents the model from silently redesigning the protocol, skipping tests, or substituting a demo architecture for the production architecture.

The human reviewer remains responsible for architecture, cryptography, native dependencies, release signing, and hardware acceptance.

## 2. Mandatory context order

Before changing code, the coding model must read:

1. `README.md`;
2. the current goal in `docs/08_IMPLEMENTATION_GOALS.md`;
3. the directly relevant normative documents;
4. all accepted ADRs;
5. existing tests and public APIs in the affected crates.

For protocol work, it must also read `03_PROTOCOL_SPECIFICATION.md`, `19_PAYLOAD_SCHEMAS.md`, `schemas/otx1.cddl`, and the committed test vectors. For security work, it must read `05_SECURITY_THREAT_MODEL.md`. For camera work, it must read `04_CAMERA_AND_OPTICAL_PIPELINE.md`.

## 3. Standard task prompt template

Copy and fill this template for each coding session:

```text
You are implementing Goal <N>, task <name>, in Optical Transfer Desktop.

Read first:
- README.md
- docs/08_IMPLEMENTATION_GOALS.md (Goal <N>)
- <relevant documents and ADRs>

Scope:
- <small, concrete deliverable>

Must preserve:
- clean crate boundaries;
- no network dependency or telemetry;
- bounded queues and streaming file processing;
- no unsafe code unless the approved native adapter requires an audited wrapper;
- no cryptographic invention;
- OTX/1 wire compatibility and committed test vectors.

Required output:
1. inspect current implementation and state assumptions;
2. propose a short file-level plan;
3. implement only the stated scope;
4. add or update tests;
5. run the exact verification commands;
6. summarize changed files, test evidence, risks, and remaining work.

Do not:
- weaken lints;
- replace typed errors with strings;
- add broad dependencies without license review;
- alter protocol bytes without updating the spec and vectors;
- claim hardware behavior without a recorded hardware test.
```

## 4. Goal-specific starter prompts

### Goal 0 prompt

```text
Create the Rust 2024 workspace and Tauri 2 application skeleton exactly as documented. Pin toolchains, add workspace lints, CI, cargo-deny policy, and empty crates with documented responsibilities. Do not add camera, QR, FEC, or cryptographic implementation yet. The result must compile and all lint/test/build commands in the Goal 0 exit gate must pass.
```

### Goal 1 prompt

```text
Implement only the OTX/1 fixed frame codec and virtual optical channel. Treat docs/03_PROTOCOL_SPECIFICATION.md, docs/19_PAYLOAD_SCHEMAS.md, and schemas/otx1.cddl as normative. Use checked arithmetic and explicit big-endian fields; do not transmute structs. Add deterministic vectors, property tests, parser fuzz target, fake clock, and loss/duplicate/corruption/reorder simulation. No camera or UI code.
```

### Goal 2 prompt

```text
Implement the standard QR laboratory and one-way counter link. Keep ZXing and camera details behind the documented traits. Capture queues must be bounded and stale frames dropped. Do not send image data over Tauri JSON IPC. Mark this stage as insecure lab mode. Produce measured frame/decode statistics rather than claiming throughput.
```

### Goal 3 prompt

```text
Implement duplex HELLO/control behavior and deterministic role election without pretending placeholder cryptography is production security. Add scheduler priorities, replay/sequence bookkeeping, RTT metrics, calibration, and adaptive downgrade/upgrade hysteresis. Prove with virtual-channel and two-laptop test procedures.
```

### Goal 4 prompt

```text
Implement the approved X25519 + HKDF-SHA256 + ChaCha20-Poly1305 secure session and six-digit SAS. Centralize nonce generation, bind the full handshake transcript, authenticate headers as AAD, enforce replay windows, and redact logs. Add deterministic vectors and mutation tests. Do not substitute algorithms or write custom cryptographic primitives.
```

### Goal 5 prompt

```text
Implement streaming single-file transfer with selective-repeat ACKs, block checkpoints, safe partial files, SHA-256 verification, and atomic commit. Never load a whole file into memory and never expose the final destination before verification. Include disk-full, collision, cancellation, and path-traversal tests.
```

### Goal 6 prompt

```text
Add sampled Zstandard compression, RaptorQ through the FecFactory adapter, batch transfer, and fair simultaneous directions. Keep authenticated packet rejection before FEC. Bound active decoder memory. Include deterministic incompressible/compressible fixtures and loss tests.
```

### Goal 7 prompt

```text
Add versioned, crash-safe journals and fresh-session resume at verified block boundaries. Journals must contain no traffic keys, ephemeral private keys, or raw resume capability. Derive per-stream capabilities, store sender credentials through the OS-protected ResumeSecretStore, require a fresh SAS-confirmed session, validate manifest/file fingerprints, and test kill/restart at each atomic update point.
```

### Goal 8 prompt

```text
Complete the documented product UI and hardware hardening without moving core logic into React. Implement DPI-exact QR rendering, accessibility, permissions, camera diagnostics, settings, and actionable errors. Record evidence on the certified hardware matrix.
```

### Goal 9 prompt

```text
Implement release engineering, support bundle, license notices, installer/uninstaller checks, signing hooks, and reproducible core builds. Keep network update behavior absent or explicitly feature-gated. Run security, fuzz, soak, and clean-machine acceptance gates.
```

## 5. Required self-review checklist

Before presenting a change, the coding model must answer:

- Which normative requirement does each public behavior implement?
- Did any wire byte, persisted field, or IPC schema change?
- Are all queue and allocation sizes bounded?
- Can an attacker-controlled length cause overflow or allocation amplification?
- Can a malformed frame panic?
- Can cancellation leave a misleading final file?
- Did logs gain sensitive fields?
- Was a new dependency added, and is its license approved?
- Are test results actual command outputs rather than assumptions?
- Which behavior still requires physical hardware verification?

## 6. Review roles

Use separate review passes when possible:

| Review pass | Focus |
|---|---|
| Architecture | crate ownership, dependencies, state machine |
| Protocol | byte layout, compatibility, bounds, replay |
| Security | transcript, keys, nonce, authentication, logging |
| Reliability | loss, duplicates, cancellation, crash recovery |
| Native/hardware | camera ownership, buffer lifetime, DPI/display |
| Product | user flow, errors, accessibility, install/uninstall |

The same model may perform multiple passes, but it must explicitly reset the review focus and cite concrete files/lines.

## 7. Anti-patterns to reject

Reject a proposed implementation if it:

- creates a single `main.rs` containing protocol, camera, crypto, and UI state;
- uses a WebSocket/HTTP server merely to connect frontend and backend;
- uses OpenCV or Python as an unbounded external subprocess in the shipping app;
- sends PNG/JPEG previews through high-frequency JSON events;
- retries every missing packet individually without ACK compression or FEC planning;
- writes encrypted payload directly as if it were authenticated before tag verification;
- stores transfer keys in the resume journal;
- silently lowers QR error correction or quiet zone to improve a benchmark;
- disables tests or lints to make a goal pass;
- describes an unrun test as passed.

## 8. PR completion template

```markdown
## Scope

## Normative references

## Design decisions

## Files changed

## Verification run
- [ ] cargo fmt --check
- [ ] cargo clippy ...
- [ ] cargo test ...
- [ ] frontend lint/typecheck (if applicable)
- [ ] protocol vectors (if applicable)
- [ ] hardware procedure and result (if applicable)

## Security and privacy impact

## Compatibility impact

## Measurements

## Known limitations / next goal
```

## 9. Human stop points

The coding agent must stop and request architectural review before:

- changing the 48-byte fixed header;
- adding or replacing cryptographic algorithms;
- introducing unsafe native code;
- changing destination overwrite policy;
- adding any network capability, updater, telemetry, crash upload, or cloud service;
- adopting a dependency with copyleft or unclear licensing outside the approved matrix;
- changing the release performance gate based only on synthetic tests.

It may continue other nonblocked work and report the decision needed rather than fabricating approval.

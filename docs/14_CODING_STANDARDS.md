# 14. Coding Standards

## 1. Scope

These rules are normative for production code, tests, tools, and build scripts. Deviations require an ADR or an explicit review note explaining why the rule is inappropriate for that component.

## 2. Rust workspace rules

### 2.1 Language and compiler

- Rust edition: `2024`.
- Minimum supported compiler for the first release line: the version pinned in `rust-toolchain.toml`.
- Production builds must use the committed `Cargo.lock`.
- `unsafe` is forbidden by default with `#![forbid(unsafe_code)]` in project crates.
- A crate that must wrap native code may contain `unsafe` only in one audited module, documented with invariants and covered by boundary tests.

### 2.2 Lints

Workspace lints must include at least:

```toml
[workspace.lints.rust]
unsafe_code = "forbid"
missing_docs = "warn"
unreachable_pub = "warn"
unused_must_use = "deny"

[workspace.lints.clippy]
all = "warn"
pedantic = "warn"
nursery = "warn"
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
unimplemented = "deny"
indexing_slicing = "warn"
cast_possible_truncation = "warn"
```

Exceptions must be narrow `#[allow(...)]` annotations with a reason comment. Do not weaken a lint globally merely to silence generated or adapter code.

### 2.3 Error handling

- Library crates define typed errors using `thiserror` or an equivalent zero-boilerplate error enum.
- Application boundaries may use `anyhow::Context` for diagnostic enrichment.
- Never use error strings as machine-readable control flow.
- Every external I/O error must retain operation and path/device context.
- Protocol parsing errors must distinguish at least: truncated, wrong magic, unsupported version, invalid enum, length overflow, CRC mismatch, authentication failure, replay, and policy rejection.
- User-visible errors must map from internal errors through a stable `ErrorCode` catalog.

Example:

```rust
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("frame is shorter than the fixed header")]
    Truncated,
    #[error("payload length exceeds negotiated maximum: {actual} > {maximum}")]
    PayloadTooLarge { actual: usize, maximum: usize },
    #[error("header CRC mismatch")]
    HeaderCrcMismatch,
}
```

### 2.4 Ownership and boundaries

- Raw camera buffers remain owned by the capture pipeline and are passed by immutable reference or pooled ownership.
- Do not copy full frames across Tauri IPC.
- Secret key material uses dedicated newtypes and zeroization where supported.
- Protocol integers use explicit endian conversion; no struct transmutation.
- Paths are represented as `Path`/`PathBuf`, never concatenated strings.
- File sizes and offsets use checked `u64`; allocations require checked conversion to `usize`.

### 2.5 Concurrency

- Each long-lived subsystem has one owner task/actor.
- Shared mutable global state is prohibited.
- Channels must be bounded unless a written proof explains why unbounded growth is impossible.
- The capture queue policy is drop-oldest, not block-camera-thread.
- Cancellation uses a structured token propagated to child tasks.
- Every spawned task has an owner, shutdown path, and join/error policy.
- Do not hold synchronous mutex guards across `.await`.

### 2.6 Time

- Protocol deadlines use monotonic time internally.
- Wall-clock timestamps are metadata only and never determine packet validity.
- Tests use an injected `Clock` trait or paused Tokio time.
- Timeout and retry constants are named and profile-configurable.

## 3. TypeScript and React rules

- TypeScript runs with `strict`, `noUncheckedIndexedAccess`, and `exactOptionalPropertyTypes`.
- No `any`; use `unknown` and validate.
- Runtime IPC payloads are parsed with generated or handwritten schema validators.
- React components are presentation-oriented; transfer/session state lives in a store fed by backend snapshots.
- Do not implement cryptography, protocol framing, file I/O, or camera decoding in the frontend.
- Avoid polling. Use Tauri channels/events for streaming state changes and commands for deliberate operations.
- UI actions must be idempotent or disabled while the backend action is pending.
- All user-visible text comes from localization resources, including errors.

## 4. API naming

| Item | Convention | Example |
|---|---|---|
| Rust type | PascalCase | `SessionSnapshot` |
| Rust function/field | snake_case | `accept_batch` |
| TypeScript type | PascalCase | `TransferSnapshot` |
| TypeScript function | camelCase | `confirmPairing` |
| Tauri command | snake_case | `session_start_pairing` |
| Tauri event/channel | dotted lower case | `otx.session.snapshot` |
| Protocol enum | SCREAMING_SNAKE in docs, numeric on wire | `KEY_CONFIRM = 0x05` |
| Error code | domain + number | `CAMERA-002` |

Public names should express domain intent. Avoid vague names such as `Manager`, `Helper`, `Utils`, `Data`, or `Processor` unless narrowed by a specific domain noun.

## 5. Logging and observability

### 5.1 Structured fields

Use structured logs with stable fields:

```text
component, event, level, session_id_short, transfer_id_short,
direction, frame_type, sequence, camera_id_hash, error_code,
elapsed_ms, queue_depth, decode_result
```

### 5.2 Redaction rules

Never log:

- file content or QR payload bytes;
- full file paths by default;
- private keys, shared secrets, derived keys, nonces, authentication tags;
- full session IDs or peer identity keys;
- SAS values after confirmation;
- raw camera frames unless the user explicitly enables a diagnostic capture and acknowledges its sensitivity.

Diagnostics must hash or truncate identifiers. A support bundle is opt-in and previewable before export.

## 6. Cryptographic implementation rules

- Only approved libraries and constructions from `05_SECURITY_THREAT_MODEL.md` may be used.
- No custom cipher, random number generator, key exchange, MAC, or password derivation.
- Nonce construction is centralized in `otx-crypto`; callers cannot provide arbitrary nonces.
- Sequence exhaustion fails closed before nonce reuse.
- Authentication is verified before plaintext is passed to parsing/FEC/storage.
- Constant-time comparison is used for secret or authentication values.
- Test vectors include positive and one-bit mutation cases.

## 7. File and storage rules

- Never write directly to the final destination name during receive.
- Use a controlled partial directory and atomic final rename where the filesystem permits.
- Sanitize received names into leaf filenames; directory traversal and absolute paths are rejected.
- Preserve the original offered name as display metadata, not as an unchecked filesystem path.
- Preflight free space with safety margin, but still handle runtime disk-full errors.
- Journal updates use write-temp, flush, and atomic replace.
- Completed blocks are marked only after bytes and journal state are durable according to the selected durability policy.

## 8. Testing requirements per change

A production code change must include at least one of:

- a unit test proving the new branch;
- a protocol vector;
- a virtual-channel integration test;
- a hardware test record for camera/display-specific changes;
- a reason in the PR explaining why a test cannot be automated.

Bug fixes must first add a failing regression test unless the defect is exclusively hardware-dependent.

## 9. Documentation rules

- Public APIs document invariants, errors, cancellation, and security implications.
- Protocol changes update the normative protocol document and vectors in the same commit.
- User-visible behavior changes update product/UI requirements.
- Dependency additions update the license matrix and `cargo deny` policy.
- Comments explain why, not syntax.

## 10. Commit and pull-request rules

- Keep protocol, refactor, and formatting changes separable where practical.
- Conventional commit prefixes are recommended: `feat`, `fix`, `refactor`, `test`, `docs`, `build`, `ci`, `chore`.
- Every goal PR includes: scope, decisions, test evidence, risks, deferred work, and screenshots/metrics where relevant.
- AI-generated code receives the same review standard as handwritten code.
- No PR is merged with ignored failing tests or unexplained lint suppression.

## 11. Forbidden shortcuts

- Parsing with unchecked slicing.
- `unwrap`, `expect`, `panic!`, `todo!`, or `unimplemented!` in reachable production paths.
- Sending base64 camera images through frontend events.
- Storing a whole offered file in RAM.
- Using CRC as a security mechanism.
- Reusing a session key after process restart.
- Inferring successful delivery from displayed frames rather than verified receiver state.
- Marking a file complete before digest verification and atomic commit.

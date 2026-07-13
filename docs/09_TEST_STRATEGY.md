# 09. Test Strategy

## 1. Test philosophy

The optical medium is inherently lossy and difficult to reproduce with hardware alone. The project therefore uses two complementary test layers:

1. deterministic virtual-channel tests for protocol correctness and failure injection;
2. hardware optical tests for camera, display, timing, focus, exposure, and packaging behavior.

A test that depends only on protocol bytes must not require a camera.

## 2. Test pyramid

| Layer | Scope | Frequency |
|---|---|---|
| Unit | serialization, validation, crypto, scheduling, path rules | every commit |
| Property | parser, state transitions, arithmetic, scheduler invariants | every commit/CI |
| Fuzz | arbitrary frames and CBOR payloads | continuous/nightly |
| Component | QR codec, camera adapter, storage adapter, FEC adapter | every PR where supported |
| Integration | two peers over virtual channel | every PR |
| Optical hardware | two real endpoints | daily/manual release matrix |
| Soak/stress | repeated sessions, large files, interruptions | nightly/release |
| Security | replay, tamper, traversal, dependency audit | every PR/release |
| Packaging | clean VM install/uninstall and signed artifact | release candidate |

## 3. Unit-test coverage by crate

### `otx-protocol`

- exact header offsets and lengths;
- big-endian encoding;
- CRC known vectors;
- all frame type/flag combinations;
- invalid magic, version, reserved bits, and lengths;
- maximum size and allocation caps;
- deterministic CBOR ordering;
- unknown optional versus mandatory frame handling;
- checked ceiling division and size arithmetic.

### `otx-crypto`

- fixed HKDF and AEAD vectors;
- role A/B key correspondence;
- direction keys differ;
- nonce format and uniqueness;
- changed associated-data bit fails;
- changed ciphertext/tag bit fails;
- wrong sequence fails;
- all-zero X25519 shared secret rejected;
- SAS deterministic and zero-padded;
- sequence exhaustion refuses encryption.

### `otx-session`

- simultaneous HELLO role election;
- duplicate HELLO idempotence;
- mismatched transcript rejection;
- confirmation timeout;
- replay-window edges;
- stale ACK ignored;
- control priority over data;
- suspend and recovery timers;
- state invariants for every transition;
- cancellation at every state.

### `otx-transfer`

- manifest arithmetic;
- block segmentation including zero-byte and exact-boundary files;
- ACK interpretation;
- direct mode retransmission;
- systematic/repair scheduling;
- compression decision threshold;
- digest mismatch handling;
- multi-stream fairness;
- progress never exceeds total;
- progress never decreases except an explicitly restarted stream.

### `otx-storage`

- filename sanitization corpus;
- Windows reserved names;
- collision policies;
- partial path containment;
- journal atomic replacement;
- disk-full and permission errors;
- final rename failure;
- cleanup only removes owned tokens;
- decompression output cap.

### `otx-codec-qr`

- each profile encodes max-size pristine frame;
- pristine round-trip raw bytes;
- rotations;
- scaled images;
- quiet-zone enforcement;
- arbitrary binary bytes including zero and invalid UTF-8;
- decoder result count cap;
- malformed image dimensions.

### `otx-fec`

- RaptorQ object transmission information round-trip;
- every source block length boundary;
- recovery with source-only symbols;
- recovery with source and repair mixtures;
- duplicate symbol handling;
- insufficient-symbol status;
- corrupted symbol rejected before adapter input;
- memory cap for active blocks.

## 4. Property tests

Recommended properties:

```text
parse(serialize(frame)) == frame
serialize(parse(bytes)) == canonical_bytes
valid frame length == 48 + payload_len + 4
sequence allocator never repeats
replay window accepts each sequence at most once
verified_bytes <= total_bytes
atomic commit implies digest_verified
session Established implies keys_present && both_confirms
Closed implies keys_absent
sanitized_name has no path separator or reserved form
```

Generate bounded manifests and control payloads with `proptest`.

## 5. Fuzz targets

Create independent fuzz targets:

- `fuzz_frame_parser`;
- `fuzz_hello_cbor`;
- `fuzz_manifest_cbor`;
- `fuzz_ack_cbor`;
- `fuzz_state_machine_actions`;
- `fuzz_filename_sanitizer`;
- `fuzz_journal_reader`;
- `fuzz_qr_decoded_payload`.

Native image decoder fuzzing is handled through upstream tests plus local corpus/sanitizer jobs where build time permits.

Fuzz success condition is no panic, out-of-bounds access, unbounded allocation, hang beyond watchdog, or invariant violation.

## 6. Virtual optical channel

### 6.1 Model

The testkit transports rendered frame bytes or rendered images between two peer actors.

Config:

```rust
pub struct ChannelFaults {
    pub drop_rate: f64,
    pub duplicate_rate: f64,
    pub corruption_rate: f64,
    pub min_delay_ms: u64,
    pub max_delay_ms: u64,
    pub reorder_window: usize,
    pub blackout_schedule: Vec<TimeRange>,
    pub seed: u64,
}
```

Image mode additionally supports perspective, blur, glare, scale, brightness, and inter-frame blending.

### 6.2 Required scenarios

| Scenario | Parameters | Expected result |
|---|---|---|
| Clean | no faults | exact completion |
| Moderate loss | 10% drop, 5% duplicate | completion |
| Harsh loss | 25% drop, 10% duplicate, reorder 20 | completion or deterministic policy timeout |
| Blackout | 10 seconds mid-transfer | suspend and resume |
| Corruption | 5% random byte corruption | corrupted frames discarded |
| Replay | inject prior authenticated frames | no duplicate processing |
| Cross-session | mix two sessions | wrong-session frames discarded |
| Slow receiver | disk worker delayed | FLOW pause/backpressure |
| ACK loss | drop 30% control frames | eventual completion |
| Bidirectional | equal large streams | no starvation |

Every failure prints the seed and event trace.

## 7. Protocol conformance vectors

Commit vectors in `test-vectors/`:

- header with zero payload;
- HELLO deterministic CBOR;
- role election pair;
- session ID and transcript hash;
- HKDF output partitions;
- encrypted KEEPALIVE;
- DATA frame;
- ACK payload;
- invalid CRC samples;
- tampered AEAD samples.

Vectors include human-readable JSON plus canonical binary/hex files.

## 8. Hardware test matrix

Minimum release matrix:

| ID | Device pair | Cameras | Display scaling | Lighting |
|---|---|---|---|---|
| H1 | primary Lenovo laptop ↔ second Windows laptop | built-in ↔ built-in | 100% | normal indoor |
| H2 | same pair | built-in ↔ USB webcam | 125% | normal indoor |
| H3 | same pair | USB ↔ built-in | 150% | dim indoor |
| H4 | laptop ↔ external monitor desktop | webcam ↔ built-in | 100% | bright indoor |
| H5 | two laptops | built-in ↔ built-in | 200% | mild glare |

For every pair record:

- camera backend/format;
- calibration duration;
- selected QR profile and fps;
- 60-second decode ratio;
- verified throughput;
- CPU and memory;
- obstruction recovery;
- camera release/reopen result.

## 9. Optical geometry tests

At each hardware pair test:

- distances 30, 60, 90, and 120 cm where physically reasonable;
- yaw angles 0°, 10°, 20°, and failure threshold;
- partial QR clipping;
- window movement and resize;
- screen brightness 40%, 70%, 100%;
- room light changes;
- autofocus disturbance caused by hand movement;
- alternate display scaling.

The support guide uses measured failure thresholds, not guessed values.

## 10. Soak and stress tests

### S1. Pairing soak

1000 virtual pairings and 100 hardware pairings. Check key destruction, camera release, and no handle growth.

### S2. Transfer soak

- Virtual nightly: 100 consecutive 10 MiB transfers with random content and 5% loss.
- Hardware release: at least one verified 100 MiB transfer plus a 12-hour mixed workload of 1–10 MiB files, periodic blackouts, and session reconnects.

The hardware gate is duration-based rather than demanding 100 extremely slow 100 MiB optical transfers.

### S3. Long session

Eight-hour established session with periodic small transfers and blackouts.

### S4. Large file

At least 1 GiB synthetic file; verify bounded memory and journal behavior.

### S5. Queue pressure

Artificially slow disk and decoder; verify bounded queues and control responsiveness.

### S6. Restart recovery

Terminate sender and receiver at randomized block checkpoints and test documented resume behavior.

## 11. Security tests

- downgrade capability in HELLO and verify SAS/transcript changes;
- substitute ephemeral public key;
- confirm mismatched SAS rejection;
- alter encrypted header field;
- reuse nonce in a test-only harness and assert detector/invariant;
- inject very old and future sequence values;
- malformed CBOR nesting and huge lengths;
- path traversal and Unicode edge cases;
- decompression bomb declaration mismatch;
- support bundle redaction test;
- default build outbound-network test using firewall or packet capture.

## 12. Performance benchmarks

Use Criterion or a stable benchmark harness for:

- frame serialize/parse;
- ChaCha20-Poly1305 seal/open at expected payload sizes;
- QR encode per profile;
- QR decode on fixture images;
- RaptorQ encode/decode for block and symbol sizes;
- compression sample and streaming throughput;
- journal checkpoint;
- scheduler selection.

Benchmarks are tracked as trends. They are not used as flaky hard CI gates except for gross regression thresholds on dedicated hardware.

## 13. UI tests

- state-driven component tests using mocked typed API;
- incoming approval workflow;
- SAS confirmation workflow;
- pause/cancel confirmation;
- link-interrupted overlay;
- localization key completeness;
- keyboard navigation;
- DPI visual snapshots where stable;
- no raw backend errors exposed.

## 14. Packaging tests

On a clean Windows VM:

1. install without development prerequisites;
2. launch and enumerate camera;
3. complete a transfer;
4. verify no unexpected firewall prompt/network connection;
5. verify logs and partial directory locations;
6. upgrade or reinstall according to supported policy;
7. uninstall;
8. verify user data retention/removal policy;
9. verify signature and third-party notices.

## 15. Release gate report

Each release candidate produces a signed or checksummed test report containing:

- commit and dependency lock hashes;
- protocol vector result;
- unit/property/fuzz duration;
- hardware matrix summary;
- throughput distributions;
- known camera failures;
- security checks;
- installer checks;
- unresolved risk register items.

# 02. System Architecture

## 1. Architectural style

The application uses a layered hexagonal architecture. Protocol and transfer logic depend on interfaces, not Tauri, cameras, ZXing, or operating-system APIs.

```mermaid
flowchart LR
    UI[React UI] --> IPC[Tauri Commands / Channels]
    IPC --> APP[Application Orchestrator]
    APP --> SESSION[OTX Session Engine]
    SESSION --> TRANSFER[Transfer Engine]
    SESSION --> CODEC[Optical Codec Port]
    SESSION --> CAMERA[Camera Port]
    TRANSFER --> FEC[FEC Port]
    TRANSFER --> STORE[Storage Port]
    SESSION --> CRYPTO[Crypto Service]
    CODEC --> ZXING[ZXing-C++ Adapter]
    CAMERA --> NOKHWA[Nokhwa Adapter]
    FEC --> RAPTORQ[RaptorQ Adapter]
```

## 2. Workspace crates

### 2.1 `otx-protocol`

Responsibilities:

- normative frame constants and enums;
- fixed-header serialization and validation;
- control-payload schemas;
- capability encoding;
- version negotiation;
- deterministic test vectors;
- no crypto implementation, camera, filesystem, or UI dependency.

Public API must be usable in `no_std` only if that does not materially complicate release 1. The default design assumes `std`.

### 2.2 `otx-crypto`

Responsibilities:

- ephemeral X25519 key generation and shared-secret derivation;
- transcript hashing;
- HKDF key schedule;
- per-direction ChaCha20-Poly1305 sealing/opening;
- nonce construction and sequence exhaustion checks;
- six-digit short authentication string;
- secret zeroization wrappers.

This crate accepts serialized header bytes as AEAD associated data. It does not understand files.

### 2.3 `otx-session`

Responsibilities:

- simultaneous HELLO handling and deterministic role election;
- session state machine;
- frame sequencing and replay window;
- control/data queue priority;
- heartbeat, timeout, pause, cancel, and error propagation;
- mapping decoded optical frames into protocol actions;
- exposing state snapshots to the application layer.

### 2.4 `otx-transfer`

Responsibilities:

- outgoing and incoming batch manifests;
- stream identifiers and per-file lifecycle;
- compression sampling and streaming compression;
- block segmentation;
- systematic and repair-symbol scheduling;
- acknowledgement interpretation;
- SHA-256 verification;
- progress based on verified bytes;
- resume metadata and protected resume-capability references;

### 2.5 `otx-codec`

Defines the optical codec contract:

```rust
pub trait OpticalCodec: Send + Sync {
    fn id(&self) -> CodecId;
    fn profiles(&self) -> &[CodecProfile];
    fn encode(&self, profile: ProfileId, frame: &[u8]) -> Result<RenderedSymbol, CodecError>;
    fn decode(&self, image: ImageView<'_>, hints: DecodeHints) -> Result<Vec<DecodedSymbol>, CodecError>;
}
```

`RenderedSymbol` is a transport-neutral enum. Standard QR returns a bit-packed module matrix
(`dimension`, `quiet_zone_modules`, and row-major bits), which is only a few kilobytes and lets the
dedicated UI canvas render at an exact integer scale. A future non-matrix codec may return a bounded
monochrome/raster surface. The enum must expose exact logical dimensions and must never require
browser interpolation.

### 2.6 `otx-codec-qr`

Responsibilities:

- ZXing-C++ Rust-wrapper integration;
- standard QR encode and decode;
- profile table: error correction, target version range, quiet zone, pixel scale;
- binary payload handling;
- image rotations and grayscale views;
- optional multi-candidate decode.

### 2.7 `otx-camera`

Defines:

```rust
pub trait CameraBackend: Send {
    fn enumerate(&self) -> Result<Vec<CameraDevice>, CameraError>;
    fn capabilities(&self, id: &CameraId) -> Result<Vec<CameraFormat>, CameraError>;
    fn open(&mut self, request: CameraRequest) -> Result<Box<dyn CameraStream>, CameraError>;
}

pub trait CameraStream: Send {
    fn next_frame(&mut self, deadline: Instant) -> Result<CameraFrame, CameraError>;
    fn set_control(&mut self, control: CameraControl) -> Result<ControlResult, CameraError>;
    fn stop(&mut self) -> Result<(), CameraError>;
}
```

Initial implementation uses Nokhwa. A Windows-specific alternative may be added without affecting `otx-session`.

### 2.8 `otx-fec`

Defines block erasure-code operations. Release 1 adapter uses the `raptorq` crate.

```rust
pub trait FecEncoder {
    fn source_symbols(&self) -> u32;
    fn symbol_size(&self) -> u16;
    fn systematic(&self, esi: u32) -> Result<Symbol, FecError>;
    fn repair(&self, esi: u32) -> Result<Symbol, FecError>;
}

pub trait FecDecoder {
    fn receive(&mut self, symbol: Symbol) -> Result<DecodeStatus, FecError>;
    fn recover(&mut self) -> Result<Option<Vec<u8>>, FecError>;
}
```

The adapter must preserve the RaptorQ Object Transmission Information needed for decoding.

### 2.9 `otx-storage`

Responsibilities:

- destination path validation;
- partial-file naming;
- sparse or sequential block writes;
- journal transaction boundaries;
- fsync policy;
- atomic rename on success;
- cleanup and stale-partial discovery;
- restrictive file permissions where supported;
- transformed-source spool files for precomputed compressed manifests;
- platform `ResumeSecretStore` adapters such as user-scoped Windows DPAPI.

### 2.10 `otx-observability`

Responsibilities:

- metrics names and aggregation;
- structured tracing spans;
- redaction policy;
- support-bundle export;
- rolling local log retention.

### 2.11 `otx-testkit`

Responsibilities:

- deterministic virtual display-camera channel;
- configurable drop, duplicate, corruption, delay, and reorder behavior;
- synthetic perspective warp, blur, brightness, glare, and scaling;
- protocol peer harness;
- fake clock;
- deterministic random seeds.

## 3. Runtime process and thread model

Tauri's Rust core runs the protocol. The WebView does not handle camera frames or decode QR symbols.

```mermaid
flowchart TD
    CAM[Camera Capture Thread] -->|bounded, drop-oldest: 2| PRE[Preprocess / ROI Thread]
    PRE -->|bounded: 2| DEC1[Decode Worker 1]
    PRE -->|bounded: 2| DEC2[Decode Worker 2]
    DEC1 --> RX[Session RX Actor]
    DEC2 --> RX
    RX --> XFER[Transfer Actor]
    XFER --> DISK[Storage Worker]
    RX --> TX[Session TX Actor]
    TX --> ENC[QR Encode Worker]
    ENC --> DISPLAY[Native state / UI symbol surface]
    PRE --> PREVIEW[Preview Throttle 5-10 fps]
    PREVIEW --> CHANNEL[Tauri Channel]
    XFER --> EVENTS[Small state events]
    EVENTS --> UI[React UI]
```

### 3.1 Actor ownership

- `SessionActor` owns session keys, sequence counters, timers, and protocol state.
- `TransferActor` owns stream maps and block schedulers.
- `CameraWorker` owns the native camera handle.
- `DisplayScheduler` owns the currently displayed symbol and frame deadline.
- `StorageWorker` owns incoming file handles.

No key or file handle is owned by the UI layer.

### 3.2 Queue policies

| Queue | Capacity | Full behavior |
|---|---:|---|
| Camera raw frames | 2 | drop oldest |
| Preprocessed decode jobs | 2 per worker | drop oldest |
| Decoded protocol frames | 256 | drop invalid/duplicate first; backpressure if valid flood |
| Control transmit | 128 | never drop; merge superseded ACKs |
| Data transmit | 512 descriptors | backpressure producer |
| Disk writes | 64 blocks | backpressure transfer actor |
| UI state updates | latest snapshot | coalesce |
| Preview frames | 1 | replace latest |

## 4. Display path

The sender never pushes high-rate symbols through generic JSON events. For standard QR, the Rust
codec returns a **bit-packed module matrix**. `DisplayScheduler` assigns a random presentation token
and sends the matrix through the dedicated `otx.display.symbol` binary channel. A dedicated,
non-React-updated `<canvas>` paints the matrix.

The display contract is:

1. UI validates schema version, dimensions, bit count, and current token.
2. UI chooses the largest integer pixel scale that fits the reserved panel.
3. UI clears the full surface to the profile background and paints modules with image smoothing off.
4. UI waits for the next `requestAnimationFrame`, then calls `display_presented(token, monotonic_ms)`.
5. Rust marks `visible_from` only after a valid current-token acknowledgement.
6. The frame remains until both `minimum_hold_ms` elapsed and the scheduler has a ready successor.
7. A missing acknowledgement causes the current symbol to remain visible and raises a display-health
   warning; it never causes a blank or rapid uncontrolled advance.

Rules:

- no CSS transforms or size animation while a symbol is active;
- canvas backing pixels, not only CSS size, use the computed integer scale;
- fixed black/white compatibility palette and full opacity;
- the quiet zone is part of the matrix allocation;
- status borders and text remain outside the optical surface;
- a stale or fabricated presentation token is ignored;
- raster fallback payloads have a negotiated hard byte cap and use the same presentation handshake.

This acknowledgement is a scheduling signal, not a security boundary. Protocol correctness cannot
depend on the WebView behaving honestly; timeouts and peer observations remain authoritative.

## 5. Camera path

1. Capture frame with timestamp and format metadata.
2. Convert to luminance if the decoder path benefits.
3. Apply current region of interest from tracker.
4. If tracking confidence is low, search the full frame at a reduced cadence.
5. Submit to one of two decode workers.
6. Normalize decoder results to raw bytes and corner points.
7. Reject symbols outside size, session, or format limits.
8. Feed valid raw frame bytes to `otx-protocol`.
9. Feed corner geometry and decode timing to adaptive controller.

## 6. Data flow for an outgoing file

Release 1 requires a complete manifest before the first DATA frame. It does not use a provisional or two-stage manifest. Preparation is streaming but may require a pre-pass or a transformed spool.

```mermaid
sequenceDiagram
    participant UI
    participant App
    participant Transfer
    participant Store
    participant FEC
    participant Session
    participant QR

    UI->>App: select files
    App->>Transfer: prepare batch
    Transfer->>Store: open source handle + capture fingerprint
    Transfer->>Transfer: hash original + sample compression
    alt compression selected
      Transfer->>Store: stream zstd into protected spool
      Transfer->>Transfer: compute transformed hash and length
    else no compression
      Transfer->>Store: rewind retained source handle
    end
    Transfer->>Transfer: verify source fingerprint unchanged
    Transfer->>Session: complete MANIFEST
    Session->>QR: encrypted frame bytes
    QR-->>Session: rendered symbol
    Session-->>UI: display symbol
    loop until blocks complete
      Transfer->>FEC: source/repair symbol request
      FEC-->>Transfer: symbol
      Transfer->>Session: DATA or REPAIR
      Session->>QR: encode
      Session-->>Transfer: encrypted ACK feedback
    end
    Transfer->>Session: FIN
    Session-->>Transfer: FIN_ACK
    Transfer->>Store: close source and remove spool/secret
```

### 6.1 Preparation rules

- The source file is opened before hashing and its stable fingerprint is recorded.
- The original SHA-256 is calculated in a bounded streaming pass.
- If compression is not selected, the same retained file handle is rewound and used as the transformed stream. The implementation rechecks length, modification metadata, and sampled content before sending; a Windows adapter SHOULD deny concurrent write/delete sharing while the handle is active.
- If compression is selected, the source is streamed once into an application-owned Zstandard spool while both original and transformed digests and lengths are calculated. Transfer reads the completed spool.
- Spool files use restrictive permissions, random names, size limits, and explicit cleanup after completion/cancel. They contain compressed plaintext and must be treated as sensitive local data.
- Source or spool mutation after manifest creation aborts the stream rather than sending bytes inconsistent with the manifest.
- Whole-file memory buffering is prohibited.

This preparation latency is an explicit release-1 tradeoff for a simple, complete, verifiable manifest. A future streaming-manifest extension requires a protocol minor-version change and separate ADR.

## 7. Application state storage

The app stores only local operational settings by default:

```text
settings.json
├─ selected_camera_id
├─ preferred_camera_format
├─ destination_directory
├─ display_theme
├─ diagnostics_enabled
├─ receive_policy
└─ update_policy
```

Transfer journals are separate and versioned. They contain no traffic keys, ephemeral private keys, or raw resume capabilities. Sender-side resume capabilities are stored through the platform secret store; the journal retains an opaque secret reference and capability hash.

```text
transfers/<transfer_uuid>/journal.cbor
├─ format_version
├─ manifest_hash
├─ file_entries
│  ├─ direction
│  ├─ resume_capability_hash
│  ├─ resume_secret_ref?
│  ├─ completed_block_bitmap
│  ├─ partial_file_token
│  └─ verified_transformed_bytes
└─ last_checkpoint_time
```

Protected credentials are stored outside the journal through `ResumeSecretStore` and removed on completion, cancellation, or cleanup.

## 8. Failure containment

- Camera failure stops only the optical workers; the UI remains responsive.
- Barcode decoder failure is converted to an error result; no panic crosses FFI.
- Storage failure pauses receive scheduling and sends an encrypted `ERROR` frame.
- UI reload does not destroy the session actor unless the application process exits.
- Protocol incompatibility ends pairing before file metadata acceptance.
- Crypto authentication failure increments a bounded metric and silently drops the frame unless a threshold indicates active interference.

## 9. Platform boundaries

### Windows release 1

- Tauri WebView2;
- MSVC Rust target;
- native camera backend selected through Nokhwa;
- installer created through Tauri bundling;
- display sleep suppression through a small Windows adapter;
- code signing optional for development, mandatory for public production release.

### macOS and Linux

Core crates compile continuously where feasible, but public support begins only after camera, permission, packaging, and hardware certification goals are complete.

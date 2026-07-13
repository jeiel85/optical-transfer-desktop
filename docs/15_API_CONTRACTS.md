# 15. API Contracts

## 1. Purpose

This document fixes the first implementation boundary between core crates, native adapters, the Tauri shell, and the React UI. Exact internal fields may evolve, but responsibilities, cancellation semantics, and data ownership must remain compatible or be changed through an ADR.

## 2. Core domain identifiers

Use strong types rather than interchangeable byte arrays.

```rust
pub struct SessionId([u8; 16]);
pub struct TransferId([u8; 16]);
pub struct BatchId([u8; 16]);
pub struct FileId([u8; 16]);
pub struct FrameSequence(u32);
pub struct BlockIndex(u32);
pub struct SymbolId(u32);
```

Identifiers crossing the UI boundary are lowercase hex or canonical UUID-like strings. Secret-bearing identifiers never cross that boundary.

## 3. Protocol crate

```rust
pub const OTX_MAGIC: [u8; 4] = *b"OTX1";
pub const FIXED_HEADER_LEN: usize = 48;
pub const FINAL_CRC_LEN: usize = 4;

pub trait FrameCodec: Send + Sync {
    fn encode(&self, frame: &OutboundFrame, limits: &FrameLimits)
        -> Result<Vec<u8>, FrameError>;

    fn decode(&self, bytes: &[u8], limits: &FrameLimits)
        -> Result<ParsedFrame, FrameError>;
}

pub struct OutboundFrame {
    pub frame_type: FrameType,
    pub flags: FrameFlags,
    pub session_id: SessionId,
    pub sequence: FrameSequence,
    pub stream_id: u32,
    pub block_index: u32,
    pub symbol_id: u32,
    pub payload: Vec<u8>,
}

pub struct ParsedFrame {
    pub header: FrameHeader,
    pub payload: Vec<u8>,
    pub integrity: IntegrityStatus,
}
```

`decode` must perform checked length arithmetic and verify structural CRC before returning. It does not perform AEAD authentication; that belongs to the secure channel.

## 4. Optical codec abstraction

```rust
pub trait OpticalCodec: Send + Sync {
    fn codec_id(&self) -> CodecId;
    fn capabilities(&self) -> CodecCapabilities;

    fn encode_symbol(
        &self,
        payload: &[u8],
        profile: &CodecProfile,
    ) -> Result<RenderedSymbol, CodecError>;

    fn decode_frame(
        &self,
        image: ImageView<'_>,
        hints: &DecodeHints,
    ) -> Result<Vec<DecodedSymbol>, CodecError>;

    fn self_test(&self, profile: &CodecProfile) -> Result<SelfTestReport, CodecError>;
}

pub enum RenderedSymbol {
    ModuleMatrix {
        dimension: u16,
        quiet_zone_modules: u8,
        bits_lsb0: Vec<u8>,
    },
    MonochromeRaster {
        width: u16,
        height: u16,
        stride: u16,
        pixels: Vec<u8>,
    },
}

pub struct DisplayEnvelope {
    pub schema_version: u16,
    pub presentation_token: [u8; 16],
    pub frame_sequence: u32,
    pub minimum_hold_ms: u16,
    pub symbol: RenderedSymbol,
}

pub struct DecodedSymbol {
    pub bytes: Vec<u8>,
    pub corners: [PointF; 4],
    pub quality: DecodeQuality,
}
```

The first implementation returns exactly one QR symbol per rendered image. The API permits multiple decoded symbols for future tiled mode.

## 5. Camera abstraction

```rust
#[async_trait::async_trait]
pub trait CameraBackend: Send + Sync {
    async fn enumerate(&self) -> Result<Vec<CameraDescriptor>, CameraError>;
    async fn open(
        &self,
        request: CameraOpenRequest,
    ) -> Result<Box<dyn CameraStream>, CameraError>;
}

#[async_trait::async_trait]
pub trait CameraStream: Send {
    fn active_format(&self) -> CameraFormat;
    async fn next_frame(&mut self) -> Result<CapturedFrame, CameraError>;
    async fn set_control(&mut self, control: CameraControl)
        -> Result<ControlResult, CameraError>;
    async fn close(self: Box<Self>) -> Result<(), CameraError>;
}
```

Contracts:

- `next_frame` is cancellation-aware through owner task shutdown.
- Timestamps are monotonic capture timestamps where available.
- The backend may expose unsupported controls as `ControlResult::Unsupported`, not a generic failure.
- Full-rate/raw camera frames never cross Tauri IPC. A separately throttled, downscaled, non-persisted preview may cross the purpose-built preview channel.

## 6. Secure channel

```rust
pub trait SecureChannel: Send {
    fn role(&self) -> SessionRole;
    fn session_id(&self) -> SessionId;

    fn seal(
        &mut self,
        header: &AuthenticatedHeader,
        plaintext: &[u8],
    ) -> Result<SealedPayload, CryptoError>;

    fn open(
        &mut self,
        header: &AuthenticatedHeader,
        ciphertext_and_tag: &[u8],
    ) -> Result<Vec<u8>, CryptoError>;
}
```

The implementation owns send sequence allocation and receive replay state. A caller cannot choose a reused sequence/nonce. `open` updates the replay window only after successful authentication.

## 7. FEC abstraction

```rust
pub trait BlockEncoder: Send {
    fn source_symbols(&self) -> u32;
    fn symbol_size(&self) -> usize;
    fn symbol(&mut self, esi: u32) -> Result<EncodedSymbol, FecError>;
}

pub trait BlockDecoder: Send {
    fn add_symbol(&mut self, symbol: EncodedSymbol)
        -> Result<DecodeProgress, FecError>;
    fn try_reconstruct(&mut self) -> Result<Option<Vec<u8>>, FecError>;
}

pub trait FecFactory: Send + Sync {
    fn encoder(&self, block: &[u8], params: FecParams)
        -> Result<Box<dyn BlockEncoder>, FecError>;
    fn decoder(&self, original_len: usize, params: FecParams)
        -> Result<Box<dyn BlockDecoder>, FecError>;
}
```

`otx-transfer` is unaware of RaptorQ-specific implementation types. It reasons in source symbols, repair symbols, and verified blocks.

## 8. Storage abstraction

```rust
#[async_trait::async_trait]
pub trait ReceiveStorage: Send + Sync {
    async fn prepare(&self, offer: &AcceptedFile)
        -> Result<PartialFile, StorageError>;
    async fn write_block(
        &self,
        partial: &PartialFile,
        index: BlockIndex,
        bytes: &[u8],
    ) -> Result<(), StorageError>;
    async fn checkpoint(
        &self,
        partial: &PartialFile,
        journal: &ResumeJournal,
    ) -> Result<(), StorageError>;
    async fn commit(
        &self,
        partial: PartialFile,
        verification: VerifiedFile,
    ) -> Result<CommittedFile, StorageError>;
    async fn abort(
        &self,
        partial: PartialFile,
        policy: AbortPolicy,
    ) -> Result<(), StorageError>;
}
```

`commit` must reject an unverified file at the type level where practical. Final filename collision policy is explicit (`rename`, `replace_after_confirmation`, or `reject`).

## 9. Session actor command API

```rust
pub enum SessionCommand {
    StartPairing(PairingOptions),
    ConfirmSas { pairing_id: String, accepted: bool },
    OfferBatch(BatchDraft),
    RespondToOffer { batch_id: BatchId, decision: OfferDecision },
    PauseTransfer { transfer_id: TransferId },
    ResumeTransfer { transfer_id: TransferId },
    CancelTransfer { transfer_id: TransferId },
    ChangeCamera { camera_id: CameraId },
    Disconnect { reason: DisconnectReason },
    Shutdown,
}
```

Every command returns an immediate acceptance/result and produces authoritative state through snapshots. The UI must not manufacture optimistic transfer completion.

## 10. Snapshot model

```rust
pub struct AppSnapshot {
    pub revision: u64,
    pub app: AppStatus,
    pub camera: CameraSnapshot,
    pub session: SessionSnapshot,
    pub transfers: Vec<TransferSnapshot>,
    pub diagnostics: LinkMetricsSnapshot,
}
```

Rules:

- Revisions strictly increase within a process.
- Snapshots are immutable values.
- UI applies only snapshots with a greater revision.
- High-frequency metrics may use a separate throttled channel, maximum 10 updates/second.
- Preview frames use a native surface or purpose-built stream, not snapshot JSON.

## 11. Tauri command surface

Initial command allow-list:

| Command | Request | Response |
|---|---|---|
| `app_get_snapshot` | none | `AppSnapshotDto` |
| `app_get_version` | none | `VersionDto` |
| `camera_list` | none | `CameraDescriptorDto[]` |
| `camera_select` | camera ID | operation result |
| `display_presented` | presentation token, UI monotonic timestamp | operation result |
| `session_start_pairing` | pairing options | operation ID |
| `session_confirm_sas` | pairing ID, accepted | operation result |
| `session_disconnect` | optional reason | operation result |
| `transfer_offer_files` | native file tokens/paths chosen by dialog | batch ID |
| `transfer_respond_offer` | batch ID, decisions, destination | operation result |
| `transfer_pause` | transfer ID | operation result |
| `transfer_resume` | transfer ID | operation result |
| `transfer_cancel` | transfer ID | operation result |
| `settings_get` | none | settings DTO |
| `settings_update` | validated patch | settings DTO |
| `diagnostics_export` | destination selected by dialog | export result |

Do not expose generic filesystem, shell, HTTP, or command execution APIs to the frontend.

## 12. Tauri events/channels

| Name | Transport | Rate | Content |
|---|---|---:|---|
| `otx.app.snapshot` | channel | on state change, throttled | authoritative app snapshot |
| `otx.link.metrics` | channel | ≤10 Hz | decode/queue/RTT/profile metrics |
| `otx.display.symbol` | binary channel | one outstanding item | module matrix/raster envelope |
| `otx.camera.preview` | binary channel | default 5 Hz, max 10 Hz | downscaled JPEG/RGBA preview |
| `otx.user.attention` | event | sparse | offer, SAS, error, completion notification |
| `otx.operation.result` | event | sparse | completion of accepted long operation |

Payloads carry `schema_version` and reject unknown major versions. `display_presented` accepts only the current random token, is idempotent for that token, and has a strict request-size limit. Preview and display buffers use bounded decoding before allocation.

## 13. DTO validation

- Rust domain types do not directly derive frontend serialization unless intentionally reviewed.
- DTOs use finite numeric ranges and explicit enums.
- Unknown enum values fail with `IPC-001` rather than defaulting.
- Paths returned to UI are display-safe and may be redacted.
- Frontend validates inbound messages before applying them.
- JSON schemas in `/schemas` are the compatibility reference for settings and support bundles.

## 14. Error contract

```typescript
export interface AppErrorDto {
  schemaVersion: 1;
  code: string;
  severity: "info" | "warning" | "error" | "fatal";
  messageKey: string;
  retryable: boolean;
  details?: Record<string, string | number | boolean>;
  operationId?: string;
}
```

Selected code families:

| Prefix | Domain |
|---|---|
| `CAMERA` | enumeration, permission, stream, controls |
| `CODEC` | render/decode/profile |
| `PROTO` | frame and state protocol |
| `PAIR` | handshake/SAS |
| `CRYPTO` | authentication/replay/key exhaustion |
| `TRANSFER` | offer, scheduling, integrity |
| `STORAGE` | path, space, write, commit, journal |
| `IPC` | malformed or unauthorized frontend request |
| `APP` | lifecycle and configuration |

## 15. Cancellation and idempotency

- Start/offer commands return an operation ID.
- Repeating a request with the same idempotency key returns the existing operation where applicable.
- Cancellation is best effort until the protocol observes it; local storage safety is immediate.
- `CancelTransfer` is idempotent.
- `Disconnect` is idempotent.
- A second SAS decision after the first is rejected as stale.

## 16. Compatibility policy

- Core protocol compatibility is governed by OTX major/minor fields.
- IPC schemas are internal but versioned to support rolling frontend/backend development.
- Persisted journals contain `format_version` and migration policy.
- Unknown critical protocol flags cause rejection; unknown noncritical metadata keys are ignored and retained only when explicitly safe.

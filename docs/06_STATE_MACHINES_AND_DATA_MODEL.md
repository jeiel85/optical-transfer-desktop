# 06. State Machines and Data Model

## 1. Session state machine

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> CameraReady: camera opened
    CameraReady --> Advertising: display HELLO
    Advertising --> Provisional: peer HELLO + role/key derivation
    Provisional --> AwaitingUserConfirm: SAS ready
    AwaitingUserConfirm --> Confirming: local confirm
    AwaitingUserConfirm --> Closing: reject/timeout
    Confirming --> Established: peer KEY_CONFIRM valid
    Confirming --> Closing: auth failure/timeout
    Established --> LinkDegraded: quality below threshold
    LinkDegraded --> Established: valid frames recover
    LinkDegraded --> Suspended: no valid frame 5s
    Suspended --> Established: link returns before expiry
    Suspended --> Closing: expiry/cancel
    Established --> Closing: cancel/fatal error/app exit
    Closing --> Closed: queues drained, keys destroyed
    Closed --> [*]
```

### 1.1 State invariants

| State | Invariant |
|---|---|
| Idle | no camera stream, no session key |
| CameraReady | camera owned, no HELLO material exposed yet |
| Advertising | ephemeral secret exists; only HELLO may be sent |
| Provisional | peer HELLO accepted; session ID and keys derived |
| AwaitingUserConfirm | no file offer is accepted |
| Confirming | local confirmation recorded; waiting for encrypted peer proof |
| Established | encrypted control and data allowed |
| Suspended | keys retained temporarily; no new bulk frames scheduled |
| Closing | no new application operations admitted |
| Closed | secret material dropped; camera/display restored |

## 2. Transfer batch state

```mermaid
stateDiagram-v2
    [*] --> Draft
    Draft --> Offered: BATCH_OFFER sent
    Offered --> Accepted: BATCH_ACCEPT
    Offered --> Rejected: receiver rejects
    Accepted --> Active: first manifest accepted
    Active --> Completing: all streams FIN sent/received
    Completing --> Completed: all FIN_ACK committed
    Active --> Paused: user/link/storage pause
    Paused --> Active: resume
    Active --> Cancelled: cancel
    Paused --> Cancelled: cancel
    Active --> Failed: fatal error
    Completing --> Failed: digest/commit failure
    Completed --> [*]
    Rejected --> [*]
    Cancelled --> [*]
    Failed --> [*]
```

## 3. Outgoing stream state

```mermaid
stateDiagram-v2
    [*] --> Preparing
    Preparing --> ManifestReady: source inspected/hash plan ready
    ManifestReady --> WaitingAcceptance: MANIFEST sent
    WaitingAcceptance --> Sending: receiver accepts
    Sending --> AwaitingRecovery: source + repair scheduling
    AwaitingRecovery --> Sending: receiver requests more
    AwaitingRecovery --> Finishing: all blocks recoverable
    Finishing --> Completed: FIN_ACK committed
    Sending --> Paused
    Paused --> Sending
    Preparing --> Failed
    Sending --> Failed
    Finishing --> Failed
    Sending --> Cancelled
    Paused --> Cancelled
```

## 4. Incoming stream state

```mermaid
stateDiagram-v2
    [*] --> Offered
    Offered --> Prepared: path approved + partial opened
    Prepared --> Receiving
    Receiving --> RecoveringBlock: enough symbols
    RecoveringBlock --> Receiving: block verified
    Receiving --> AwaitingFin: all blocks verified
    AwaitingFin --> Verifying: FIN received
    Verifying --> Committing: hashes match
    Committing --> Completed: atomic rename
    Receiving --> Paused
    Paused --> Receiving
    Offered --> Rejected
    Receiving --> Failed
    Verifying --> Failed
    Committing --> Failed
    Receiving --> Cancelled
```

## 5. Core domain identifiers

```rust
#[repr(transparent)]
pub struct SessionId([u8; 16]);

#[repr(transparent)]
pub struct BatchId(uuid::Uuid);

#[repr(transparent)]
pub struct StreamId(u32);

#[repr(transparent)]
pub struct StreamUuid(uuid::Uuid);

#[repr(transparent)]
pub struct BlockIndex(u32);

#[repr(transparent)]
pub struct FrameSequence(u32);
```

Use newtypes. Do not pass untyped `u32` values across domain APIs when their semantics differ.

## 6. Session aggregate

```rust
pub struct Session {
    pub id: Option<SessionId>,
    pub local_role: Option<Role>,
    pub state: SessionState,
    pub negotiated: Option<NegotiatedCapabilities>,
    pub tx: DirectionState,
    pub rx: DirectionState,
    pub crypto: Option<SessionCrypto>,
    pub peer: Option<PeerSummary>,
    pub batches: HashMap<BatchId, TransferBatch>,
    pub link: LinkController,
    pub timers: SessionTimers,
}
```

`SessionCrypto` must not derive `Clone`, `Serialize`, or unrestricted `Debug`.

## 7. Direction state

```rust
pub struct DirectionState {
    pub next_sequence: FrameSequence,
    pub replay: ReplayWindow,
    pub last_peer_control_sequence: FrameSequence,
    pub last_valid_frame_at: Option<Instant>,
    pub control_queue: ControlQueue,
    pub data_scheduler: DataScheduler,
}
```

## 8. Transfer manifest model

```rust
pub struct FileManifest {
    pub version: u16,
    pub batch_id: BatchId,
    pub stream_id: StreamId,
    pub stream_uuid: StreamUuid,
    pub display_name: SanitizedFileName,
    pub original_len: u64,
    pub transformed_len: u64,
    pub original_sha256: [u8; 32],
    pub transformed_sha256: [u8; 32],
    pub compression: CompressionSpec,
    pub fec: FecSpec,
    pub block_size: u32,
    pub symbol_size: u16,
    pub block_count: u32,
    pub final_block_len: u32,
    pub mime_hint: Option<BoundedString<128>>,
    pub modified_at: Option<i64>,
}
```

Validation rules:

- `stream_id != 0`;
- sizes within local policy;
- `block_size` within reviewed range;
- `symbol_size` fits negotiated frame budget;
- `block_count` equals checked ceiling division of transformed length;
- final block length consistent;
- compression and FEC IDs supported;
- names already normalized and sanitized;
- CBOR strings and arrays within hard caps.

## 9. Block receive model

```rust
pub struct IncomingBlock {
    pub index: BlockIndex,
    pub logical_len: u32,
    pub decoder: Box<dyn FecDecoder + Send>,
    pub unique_symbols: RoaringBitmap,
    pub received_symbol_bytes: u64,
    pub status: BlockStatus,
    pub first_seen_at: Instant,
    pub last_progress_at: Instant,
}
```

Limit simultaneously active block decoders to a negotiated/local cap, default four per stream. Prefer the lowest incomplete blocks to bound memory and enable early journal checkpoints.

## 10. Transfer journal model

Use versioned CBOR with an outer integrity checksum. Journal writes use replace-by-temp-and-rename.

```rust
pub struct TransferJournalV1 {
    pub journal_id: uuid::Uuid,
    pub created_at: i64,
    pub updated_at: i64,
    pub manifest_hash: [u8; 32],
    pub destination_root_id: String,
    pub files: Vec<JournalFileEntry>,
}

pub struct JournalFileEntry {
    pub stream_uuid: StreamUuid,
    pub direction: TransferDirection,
    pub sanitized_name: String,
    pub original_len: u64,
    pub transformed_len: u64,
    pub resume_capability_hash: [u8; 32],
    pub resume_secret_ref: Option<String>,
    pub completed_blocks: Vec<u8>,
    pub partial_file_token: String,
    pub verified_transformed_bytes: u64,
}
```

For an outgoing stream, `resume_secret_ref` identifies a capability held by the OS-protected `ResumeSecretStore`. For an incoming stream it is `None`; only the capability hash is stored. Do not store session IDs, traffic keys, ephemeral private keys, raw resume capabilities, raw peer public keys, or file content in the journal.

## 11. Resume secret store

```rust
#[async_trait::async_trait]
pub trait ResumeSecretStore: Send + Sync {
    async fn put(&self, capability: &ResumeCapability) -> Result<SecretRef, StorageError>;
    async fn get(&self, reference: &SecretRef) -> Result<ResumeCapability, StorageError>;
    async fn delete(&self, reference: &SecretRef) -> Result<(), StorageError>;
}
```

The Windows adapter uses user-scoped DPAPI. Secret references are random opaque identifiers and cannot themselves authenticate a resume. Missing or unreadable credentials fail closed.

## 12. Scheduler model

Each direction has weighted scheduling classes:

| Class | Weight / behavior |
|---|---|
| Fatal control | immediate next frame |
| ACK/FLOW/KEY | immediate, merge duplicates where safe |
| Keepalive | deadline-based |
| Manifest/FIN | high priority |
| Retransmit/repair | normal-high |
| Systematic data | normal |
| Diagnostic/calibration | state-specific |

For simultaneous outgoing streams, use deficit round robin based on plaintext symbol bytes. A stream paused by the peer receives no bulk quantum.

## 13. Idempotency rules

- duplicate HELLO updates observation timestamps but does not regenerate keys;
- duplicate KEY_CONFIRM does not establish twice;
- duplicate manifest with identical hash is acknowledged; conflicting manifest for the same stream is fatal;
- duplicate data or repair symbol is ignored by symbol identifier;
- duplicate FIN returns the previous FIN_ACK status if still available;
- duplicate CANCEL is harmless;
- ACKs are monotonic by `ack_epoch`; stale ACKs are ignored.

## 14. Error propagation

Internal errors contain rich source information. Boundary errors expose stable codes.

```rust
pub struct PublicError {
    pub code: ErrorCode,
    pub message_key: &'static str,
    pub recoverability: Recoverability,
    pub action: SuggestedAction,
    pub correlation_id: uuid::Uuid,
}
```

The UI localizes `message_key`. It must not display raw Rust error chains in production.

## 15. Time abstraction

All protocol/session timers use a `Clock` trait in tests:

```rust
pub trait Clock: Send + Sync {
    fn now(&self) -> Instant;
    fn sleep_until(&self, at: Instant) -> Pin<Box<dyn Future<Output = ()> + Send>>;
}
```

This enables deterministic timeout, keepalive, and adaptation tests.

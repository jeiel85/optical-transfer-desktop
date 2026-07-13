# 03. OTX/1 Protocol Specification

## 1. Status and scope

This document is the normative outer-frame and state specification for **Optical Transfer eXchange version 1**, abbreviated **OTX/1**. Exact frame payload encodings and numeric registries are normative in `19_PAYLOAD_SCHEMAS.md` and `schemas/otx1.cddl`. Standard QR is the initial symbol codec, but OTX/1 is codec-independent.

All multibyte integers are unsigned and encoded in network byte order (big endian). Parsers MUST reject trailing bytes not accounted for by the header and payload length.

## 2. Terms

- **Endpoint**: one running application instance.
- **Optical frame**: OTX bytes encoded into one QR symbol.
- **Direction**: endpoint A to B or endpoint B to A.
- **Session**: one authenticated pairing with fresh ephemeral keys.
- **Stream**: a logical file transfer inside a session.
- **Block**: a bounded contiguous portion of the transformed file.
- **Source symbol**: an original RaptorQ symbol.
- **Repair symbol**: a generated RaptorQ symbol.
- **Control stream**: stream identifier zero.

## 3. Fixed frame format

Every OTX/1 frame has a 48-byte header, `payload_len` payload bytes, and a four-byte frame CRC.

| Offset | Size | Field | Description |
|---:|---:|---|---|
| 0 | 4 | `magic` | ASCII `OTX1` |
| 4 | 1 | `version_major` | `1` |
| 5 | 1 | `version_minor` | initial value `0` |
| 6 | 1 | `frame_type` | enum in section 5 |
| 7 | 1 | `flags` | bit field in section 6 |
| 8 | 16 | `session_id` | zero during initial HELLO; derived identifier afterward |
| 24 | 4 | `stream_id` | zero for control, nonzero for file streams |
| 28 | 4 | `sequence` | monotonically increasing per direction |
| 32 | 4 | `ack_sequence` | latest peer control sequence processed, or zero |
| 36 | 2 | `payload_len` | bytes following header, excluding final CRC |
| 38 | 2 | `header_len` | MUST equal 48 in OTX/1 |
| 40 | 4 | `reserved` | MUST be zero; ignored only if negotiated in future minor version |
| 44 | 4 | `header_crc32` | CRC-32 over bytes 0–43 |
| 48 | N | `payload` | plaintext handshake payload or AEAD ciphertext with tag |
| 48+N | 4 | `frame_crc32` | CRC-32 over header bytes 0–47 and payload bytes |

CRC is used for fast corruption rejection, not security. Authenticated frames rely on AEAD.

### 3.1 Maximum frame size

The negotiated codec profile defines `max_frame_bytes`. An endpoint MUST reject a decoded symbol larger than the negotiated maximum or the hard implementation cap of 4096 bytes, whichever is smaller.

For the default standard-QR profile, the target total OTX frame size is 512 bytes. With the fixed header, final CRC, and 16-byte AEAD tag, this leaves up to 444 plaintext payload bytes. Implementations MUST use the negotiated value rather than assuming 444.

### 3.2 Sequence rules

- Each direction has an independent sequence counter.
- Sequence zero is reserved for pre-key HELLO frames.
- The first encrypted frame in a direction uses sequence one.
- A sequence value MUST never be reused with the same direction key.
- A session MUST terminate before the 32-bit sequence wraps; implementations reserve a safety margin and refuse new bulk work near exhaustion.
- Receivers maintain a replay window of at least 4096 sequence numbers.

## 4. Cryptographic envelope

For encrypted frames:

- header bytes 0–47 are AEAD associated data;
- payload is ChaCha20-Poly1305 ciphertext followed by its 16-byte tag;
- nonce is 12 bytes: four-byte direction nonce prefix plus the frame sequence zero-extended to `u64` and encoded as eight-byte big-endian;
- A→B and B→A use distinct keys and nonce prefixes;
- the `ENCRYPTED` flag MUST be set.

Handshake frame types permitted without encryption are `HELLO` and `HELLO_ACK`. `KEY_CONFIRM` and all subsequent frames MUST be encrypted.

## 5. Frame types

| Value | Name | Stream | Encryption | Purpose |
|---:|---|---:|---|---|
| `0x01` | `HELLO` | 0 | no | advertise nonce, ephemeral key, versions, capabilities |
| `0x02` | `HELLO_ACK` | 0 | no | acknowledge peer HELLO and echo transcript identifiers |
| `0x03` | `KEY_CONFIRM` | 0 | yes | prove possession of derived keys and confirmed SAS |
| `0x04` | `CALIBRATE` | 0 | yes | calibration pattern metadata and measured quality |
| `0x05` | `KEEPALIVE` | 0 | yes | maintain session and measure RTT |
| `0x06` | `CAPS_UPDATE` | 0 | yes | change negotiated optical profile |
| `0x10` | `BATCH_OFFER` | 0 | yes | incoming batch summary |
| `0x11` | `BATCH_ACCEPT` | 0 | yes | accept, reject, or partially accept streams |
| `0x12` | `MANIFEST` | stream | yes | complete file manifest |
| `0x20` | `DATA` | stream | yes | systematic data symbol |
| `0x21` | `REPAIR` | stream | yes | RaptorQ repair symbol |
| `0x22` | `ACK` | 0 | yes | acknowledgement and receive-quality report |
| `0x23` | `FLOW` | 0 | yes | pause, resume, rate, and profile request |
| `0x30` | `FIN` | stream | yes | sender declares stream complete |
| `0x31` | `FIN_ACK` | stream | yes | receiver confirms digest and commit |
| `0x32` | `CANCEL` | stream or 0 | yes | cancel stream or whole session |
| `0x33` | `ERROR` | stream or 0 | yes | stable protocol/application error |
| `0x34` | `RESUME_OFFER` | 0 | yes | advertise resumable journal summary |
| `0x35` | `RESUME_ACCEPT` | 0 | yes | approve compatible resume state |

Unknown frame types in a newer minor version MUST be ignored only if the `OPTIONAL` flag is set; otherwise they cause `ERR_UNSUPPORTED_FRAME`.

## 6. Flags

| Bit | Hex | Name | Meaning |
|---:|---:|---|---|
| 0 | `0x01` | `ENCRYPTED` | payload is AEAD protected |
| 1 | `0x02` | `COMPRESSED` | logical data has negotiated compression |
| 2 | `0x04` | `FEC` | payload contains an FEC symbol |
| 3 | `0x08` | `FINAL` | final item in a logical sequence |
| 4 | `0x10` | `RETRANSMIT` | sender intentionally repeated content |
| 5 | `0x20` | `OPTIONAL` | unknown frame may be ignored |
| 6 | `0x40` | `PRIORITY` | control scheduler should prioritize |
| 7 | `0x80` | reserved | MUST be zero |

## 7. Simultaneous handshake

Both endpoints begin by repeatedly displaying `HELLO` with sequence zero.

### 7.1 HELLO payload

Canonical CBOR map with integer keys. Exact types and bounds are also represented in `schemas/otx1.cddl`:

| Key | Type | Meaning |
|---:|---|---|
| 1 | bytes(16) | endpoint nonce |
| 2 | bytes(32) | ephemeral X25519 public key |
| 3 | array | supported protocol versions |
| 4 | array | supported codec profiles |
| 5 | array | supported compression identifiers |
| 6 | array | supported FEC identifiers |
| 7 | uint | maximum accepted frame bytes |
| 8 | text | optional user-visible device label, max 64 UTF-8 bytes |
| 9 | bytes(16) | implementation instance nonce |
| 10 | uint | feature flags |

CBOR MUST use deterministic encoding. Unknown map keys are ignored.

### 7.2 Role election

After receiving a valid peer HELLO, endpoints compare tuples:

```text
(endpoint_nonce, ephemeral_public_key, implementation_instance_nonce)
```

Lexicographically smaller tuple becomes **Role A**. The other becomes **Role B**. Equality is treated as `ERR_NONCE_COLLISION`, and both regenerate HELLO material.

### 7.3 Session identifier

Let `H_A` and `H_B` be deterministic serialized HELLO payloads ordered by role. The session identifier is:

```text
session_id = SHA-256("OTX/1 session" || H_A || H_B)[0..16]
```

### 7.4 Shared secret and transcript

Each endpoint performs X25519 using its ephemeral private key and the peer public key. All-zero shared secrets MUST be rejected.

```text
transcript_hash = SHA-256(
    "OTX/1 transcript" ||
    headerless_HELLO_A ||
    headerless_HELLO_B ||
    negotiated_capabilities
)
```

HKDF-SHA-256 uses:

```text
salt = transcript_hash
IKM  = x25519_shared_secret
info = "OTX/1 key schedule"
```

Output material is divided into:

- `key_a_to_b`: 32 bytes;
- `key_b_to_a`: 32 bytes;
- `nonce_prefix_a_to_b`: 4 bytes;
- `nonce_prefix_b_to_a`: 4 bytes;
- `confirm_key`: 32 bytes;
- `resume_binding_key`: 32 bytes, used only to derive per-stream restart capabilities; it is never persisted.

### 7.5 Short authentication string

```text
sas_value = BE32(HMAC-SHA-256(confirm_key,
    "OTX/1 SAS" || transcript_hash)[0..4]) mod 1_000_000
```

Display as exactly six decimal digits with leading zeros. Both users confirm equality.

### 7.6 KEY_CONFIRM

After local confirmation, each endpoint sends encrypted `KEY_CONFIRM` containing:

| Field | Type |
|---|---|
| transcript hash | 32 bytes |
| role | 1 byte |
| confirmed SAS | uint32 |
| local policy flags | uint32 |

The session enters `ESTABLISHED` only after both valid confirmations are received.

## 8. Capability negotiation

Each codec profile includes:

```text
profile_id
codec_id
max_frame_bytes
minimum_symbol_pixels
preferred_symbol_pixels
error_correction_level
quiet_zone_modules
minimum_hold_ms
maximum_target_fps
color_mode
```

The initial profile is the highest-priority intersection satisfying both endpoints' hard limits. Profile changes use encrypted `CAPS_UPDATE` with an activation sequence. Both sides continue the old profile until the update is acknowledged.

## 9. Batch and file manifest

### 9.1 Batch offer

`BATCH_OFFER` contains:

- batch UUID;
- file count;
- total logical bytes;
- sanitized display names;
- per-file size;
- optional MIME hints;
- sender note, max 256 UTF-8 bytes;
- policy flags.

It intentionally excludes file content and may omit full digest until `MANIFEST`.

### 9.2 Manifest

Each file stream receives a nonzero random `stream_id` unique within the session. The encrypted `MANIFEST` payload contains:

| Field | Description |
|---|---|
| manifest version | `1` |
| batch UUID | 16 bytes |
| stream UUID | 16 bytes |
| original sanitized name | UTF-8 |
| original byte size | uint64 |
| transformed byte size | uint64 |
| SHA-256 of original file | 32 bytes |
| SHA-256 of transformed stream | 32 bytes |
| compression | enum |
| block size | uint32 |
| symbol size | uint16 |
| block count | uint32 |
| final block logical length | uint32 |
| MIME hint | optional text |
| modification time | optional signed Unix seconds, informational only |

The receiver validates all arithmetic using checked operations before allocating or creating files.

## 10. File transformation

Release 1 sends a complete manifest before DATA and therefore completes the following preparation first:

1. Open the source and capture a stable source fingerprint.
2. Stream the source to compute SHA-256 of the original bytes and collect up to 4 MiB of distributed compression samples.
3. If expected savings are at least 5% and compression is permitted, stream the source into a protected local Zstandard spool while computing transformed length and SHA-256.
4. Otherwise, rewind and retain the original source handle; transformed length/hash equal original length/hash.
5. Revalidate that the source/spool still matches the prepared fingerprint and manifest.
6. Split the prepared transformed stream into fixed-size blocks; default 256 KiB.
7. RaptorQ-encode each block with the negotiated symbol size.

The preparation path is bounded-memory. A compressed spool contains local compressed plaintext and follows the restrictive-permission and cleanup policy. A source change after manifest finalization is fatal to that stream.

For small files under 64 KiB, an endpoint MAY use `fec_id = NONE` and direct selective-repeat symbols.

## 11. DATA and REPAIR payloads

Binary payload before encryption:

| Offset | Size | Field |
|---:|---:|---|
| 0 | 4 | block index |
| 4 | 4 | encoding symbol ID |
| 8 | 2 | symbol length |
| 10 | 2 | FEC scheme ID |
| 12 | 4 | source block logical length |
| 16 | N | symbol bytes |

For `DATA`, encoding symbol ID identifies a systematic source symbol. For `REPAIR`, it identifies a repair symbol. The total plaintext payload MUST fit the negotiated frame budget.

## 12. ACK payload

ACKs are cumulative and replaceable. A new ACK supersedes older ACK state for the included streams. The table below is semantic; the exact integer-key CBOR map is normative in `19_PAYLOAD_SCHEMAS.md`.

```text
ack_epoch: u32
reported_at_sequence: u32
link:
  capture_fps_x100: u16
  decode_fps_x100: u16
  success_permille: u16
  median_decode_us: u32
  estimated_rtt_ms: u16
  requested_profile_id: u16 or 0
streams[]:
  stream_id: u32
  highest_completed_block: u32
  active_blocks[]:
    block_index: u32
    unique_symbol_count: u32
    decode_state: enum
    requested_repair_symbols: u16
  verified_logical_bytes: u64
```

ACK size is bounded. If all active blocks do not fit, rotate them across successive ACKs while always including the least-progressed block.

## 13. Flow control

`FLOW` operations:

- `PAUSE_STREAM`;
- `RESUME_STREAM`;
- `PAUSE_ALL`;
- `RESUME_ALL`;
- `SET_TARGET_FPS`;
- `REQUEST_PROFILE`;
- `LOW_DISK`;
- `RECEIVER_BUSY`.

A sender MUST prioritize `FLOW`, `ERROR`, `CANCEL`, ACK, and KEEPALIVE over bulk data.

## 14. Completion

### 14.1 FIN

The sender sends `FIN` after all transformed blocks have enough receiver feedback to be recoverable. FIN contains:

- stream UUID;
- original SHA-256;
- transformed SHA-256;
- original and transformed lengths;
- final manifest hash;
- sender-complete timestamp.

### 14.2 Receiver commit

The receiver:

1. verifies all blocks;
2. reconstructs transformed stream;
3. verifies transformed digest;
4. decompresses if required while computing original digest;
5. verifies original length and digest;
6. fsyncs output according to policy;
7. atomically renames partial output;
8. sends `FIN_ACK` with status `COMMITTED`.

A digest mismatch produces `ERR_DIGEST_MISMATCH` and MUST NOT commit the file.

## 15. Keepalive and timeout

- During idle established state, each endpoint sends KEEPALIVE every two seconds.
- Link-lost UI state begins after no valid peer frame for five seconds.
- Session is retained for 120 seconds of link loss by default.
- Session keys are destroyed after expiry, explicit cancel, fatal protocol error, or application shutdown.

Timeout values are configurable within safe ranges but are not negotiated protocol constants.

## 16. Restart resume authentication

Resume after process restart never reuses the previous traffic keys. Both endpoints first complete a fresh X25519/SAS-confirmed session.

### 16.1 Per-stream resume capability

When a manifest is accepted, the original sender derives:

```text
resume_capability = HMAC-SHA-256(
    resume_binding_key,
    "OTX/1 resume capability" || stream_uuid || manifest_hash
)
```

The 32-byte capability is not a file-encryption key and cannot decrypt prior traffic. It is nevertheless a bearer credential. The sender stores it through an OS-protected secret-store adapter; the ordinary transfer journal stores only an opaque secret reference and `SHA-256(resume_capability)`. The receiver stores only the hash. Session traffic keys, ephemeral private keys, and the raw capability MUST NOT be stored in the journal.

On Windows, the first implementation uses DPAPI scoped to the current user. Other platforms require an equivalent protected-store adapter before restart resume is certified. If the protected credential is unavailable, restart resume is refused and the transfer restarts from zero.

### 16.2 RESUME_OFFER

After the fresh session is established and its SAS is confirmed, the original sender sends encrypted `RESUME_OFFER` containing bounded entries:

- journal ID and stream UUID;
- manifest hash;
- resume capability;
- source-file fingerprint and current length;
- sender's completed/readable block summary;
- requested resume operation.

The receiver hashes the presented capability and compares it in constant time with the stored capability hash. It also verifies the manifest hash, partial-file fingerprint, destination identity, and verified-block state. A mismatch returns `ERR_RESUME_AUTH` or `ERR_RESUME_STATE` without exposing which secret field failed.

The capability travels only inside the fresh encrypted session. A new SAS comparison is mandatory; possession of the capability does not create a trusted-device mode and does not bypass user confirmation.

### 16.3 RESUME_ACCEPT

`RESUME_ACCEPT` contains the accepted stream UUIDs, reconciled verified-block ranges, and a fresh resume epoch. Data resumes only at verified block boundaries. Unverified partial symbols are discarded.

A completed or cancelled stream invalidates and deletes its protected capability. Repeated failed resume authentication is rate-limited and surfaced to the user.

## 17. Error codes

| Code | Meaning |
|---|---|
| `ERR_BAD_MAGIC` | invalid frame magic |
| `ERR_BAD_HEADER_CRC` | corrupted fixed header |
| `ERR_BAD_FRAME_CRC` | corrupted frame bytes |
| `ERR_UNSUPPORTED_VERSION` | no compatible protocol version |
| `ERR_UNSUPPORTED_FRAME` | mandatory unknown frame type |
| `ERR_FRAME_TOO_LARGE` | exceeds negotiated or hard cap |
| `ERR_SESSION_MISMATCH` | wrong session identifier |
| `ERR_REPLAY` | sequence outside replay policy |
| `ERR_AUTH_FAILED` | AEAD authentication failure |
| `ERR_NONCE_COLLISION` | handshake role tuple collision |
| `ERR_SAS_REJECTED` | user rejected verification code |
| `ERR_MANIFEST_INVALID` | unsafe or inconsistent manifest |
| `ERR_STORAGE_FULL` | insufficient destination storage |
| `ERR_STORAGE_IO` | filesystem operation failed |
| `ERR_FEC_DECODE` | block could not be recovered |
| `ERR_DIGEST_MISMATCH` | final digest mismatch |
| `ERR_USER_CANCELLED` | local cancellation |
| `ERR_TIMEOUT` | session or operation timeout |
| `ERR_RESUME_AUTH` | restart capability did not authenticate |
| `ERR_RESUME_STATE` | journal, manifest, or file fingerprint is incompatible |
| `ERR_INTERNAL` | unexpected internal failure |

Error frames MUST avoid sensitive path details. Local logs can include redacted OS error categories.

## 18. Versioning

- Major version changes may alter frame semantics and are not wire-compatible.
- Minor versions may add optional frame types, capability keys, or error codes.
- Endpoints select the highest mutually supported major/minor pair.
- Application version and protocol version are independent.

## 19. Parser requirements

A conforming parser MUST:

- reject headers shorter than 48 bytes;
- validate magic, major version, header length, reserved bits, and CRC before parsing payload;
- perform checked addition for total length;
- cap allocations before decoding CBOR;
- validate deterministic CBOR constraints where required;
- authenticate before interpreting encrypted payload;
- treat all decoded camera input as attacker-controlled bytes;
- never panic on arbitrary input.

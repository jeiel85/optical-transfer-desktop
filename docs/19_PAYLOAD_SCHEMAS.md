# 19. OTX/1 Payload Schemas

## 1. Normative status

This document is normative for the plaintext payload of every OTX/1 frame type. The fixed outer frame is defined in `03_PROTOCOL_SPECIFICATION.md`. The machine-readable companion is `schemas/otx1.cddl`.

Unless a frame explicitly uses a binary layout, payloads use deterministic CBOR under these rules:

- definite-length arrays, maps, byte strings, and text strings only;
- integer map keys in ascending deterministic encoded order;
- shortest integer encoding;
- no duplicate map keys;
- no CBOR tags, floating-point values, undefined values, or indefinite items;
- UTF-8 text must be valid and NFC-normalized where used as a user-visible name;
- parser nesting depth maximum 8;
- total decoded item count maximum 4096 unless a lower frame-specific bound applies;
- unknown keys are ignored only when the frame is valid under the negotiated minor version and the unknown field is noncritical;
- unknown enum values are rejected unless explicitly defined as extensible;
- values are validated before allocation or filesystem use.

The outer frame `payload_len` is authoritative for byte framing. The decoded CBOR item must consume the entire plaintext payload; trailing bytes are rejected.

## 2. Registry values

### 2.1 Roles

| Value | Name |
|---:|---|
| 0 | Role A |
| 1 | Role B |

### 2.2 Codec and profile identifiers

| Value | Name | Meaning |
|---:|---|---|
| `0x0001` | `CODEC_QR` | Standard binary QR through ZXing-C++ |
| `0x0101` | `QR_SAFE` | conservative payload/hold/error-correction profile |
| `0x0102` | `QR_BALANCED` | calibrated default profile |
| `0x0103` | `QR_DENSE` | high-density profile enabled only after self-test |
| `0x8000..0xFFFF` | experimental/private | never negotiated by a stable public release without registration |

Profiles are immutable definitions within a protocol minor version. A different setting requires a new profile ID.

### 2.3 Compression

| Value | Name |
|---:|---|
| 0 | `NONE` |
| 1 | `ZSTD` |

### 2.4 FEC

| Value | Name |
|---:|---|
| 0 | `NONE` |
| 1 | `RAPTORQ` |

### 2.5 Common decisions and statuses

| Domain | Value | Name |
|---|---:|---|
| Offer decision | 0 | reject |
| Offer decision | 1 | accept |
| Offer decision | 2 | skip |
| Collision policy | 0 | rename |
| Collision policy | 1 | reject |
| Collision policy | 2 | replace-after-confirmation |
| Decode state | 0 | collecting |
| Decode state | 1 | recoverable |
| Decode state | 2 | verified |
| Decode state | 3 | failed |
| Completion status | 0 | committed |
| Completion status | 1 | rejected |
| Completion status | 2 | failed |

## 3. HELLO (`0x01`)

Canonical CBOR map:

| Key | Name | Type | Bounds |
|---:|---|---|---|
| 1 | endpoint nonce | bytes | exactly 16 |
| 2 | ephemeral X25519 public key | bytes | exactly 32 |
| 3 | supported versions | array of `[major, minor]` | 1–16 entries; each uint8 |
| 4 | supported profile IDs | array uint16 | 1–64 unique entries |
| 5 | supported compression IDs | array uint16 | 1–16 unique entries |
| 6 | supported FEC IDs | array uint16 | 1–16 unique entries |
| 7 | maximum frame bytes | uint16 | 64–4096 |
| 8 | optional device label | text | 0–64 UTF-8 bytes |
| 9 | implementation instance nonce | bytes | exactly 16 |
| 10 | feature flags | uint64 | unknown set bits are not automatically enabled |
| 11 | implementation version | optional text | 0–32 ASCII bytes; diagnostic only |

The device label and implementation version do not influence user trust. The entire deterministic HELLO payload does influence role/session/transcript calculations.

## 4. HELLO_ACK (`0x02`)

The outer header uses the derived `session_id`, sequence zero, and stream zero.

| Key | Name | Type |
|---:|---|---|
| 1 | local HELLO hash | bytes(32) |
| 2 | peer HELLO hash | bytes(32) |
| 3 | session ID | bytes(16) |
| 4 | sender role | uint8, 0 or 1 |
| 5 | selected protocol version | `[uint8, uint8]` |
| 6 | selected profile ID | uint16 |
| 7 | selected compression ID | uint16 |
| 8 | selected FEC ID | uint16 |
| 9 | selected maximum frame bytes | uint16 |
| 10 | negotiated feature flags | uint64 |
| 11 | acknowledgement nonce | bytes(16) |

`local HELLO hash` and `peer HELLO hash` are SHA-256 over the exact deterministic payload bytes from the sender's perspective. A peer that cannot reproduce the selection aborts.

### 4.1 Negotiated-capabilities transcript bytes

The `negotiated_capabilities` input in the transcript is the deterministic encoding of this exact map:

| Key | Value |
|---:|---|
| 1 | selected protocol version |
| 2 | selected profile ID |
| 3 | selected compression ID |
| 4 | selected FEC ID |
| 5 | selected maximum frame bytes |
| 6 | negotiated feature flags |

It excludes HELLO hashes, role, and acknowledgement nonce because those are bound elsewhere in the ordered HELLO/ACK transcript.

## 5. KEY_CONFIRM (`0x03`)

Binary plaintext, exactly 41 bytes:

| Offset | Size | Field |
|---:|---:|---|
| 0 | 32 | transcript hash |
| 32 | 1 | sender role |
| 33 | 4 | six-digit SAS as uint32 big-endian |
| 37 | 4 | local policy flags uint32 big-endian |

The SAS integer must be below 1,000,000. Unknown critical policy flags abort; unknown advisory flags are ignored.

## 6. CALIBRATE (`0x04`)

Canonical CBOR map:

| Key | Name | Type / bounds |
|---:|---|---|
| 1 | calibration epoch | uint32 |
| 2 | phase | uint8: 0 begin, 1 sample, 2 result, 3 abort |
| 3 | profile ID | uint16 |
| 4 | pattern ID | uint16 |
| 5 | capture FPS ×100 | uint16 |
| 6 | decode FPS ×100 | uint16 |
| 7 | success permille | uint16, 0–1000 |
| 8 | QR width pixels | uint16 |
| 9 | QR height pixels | uint16 |
| 10 | module pixels ×100 | uint16 |
| 11 | blur score permille | uint16, 0–1000 |
| 12 | dark clipping permille | uint16, 0–1000 |
| 13 | bright clipping permille | uint16, 0–1000 |
| 14 | median decode microseconds | uint32 |
| 15 | flags | uint32 |

Result reports are advisory; both peers must explicitly agree through `CAPS_UPDATE` before changing the active profile.

## 7. KEEPALIVE (`0x05`)

Canonical CBOR map:

| Key | Name | Type |
|---:|---|---|
| 1 | ping ID | uint32 |
| 2 | sender monotonic milliseconds since session start | uint64 |
| 3 | echoed peer ping ID | optional uint32 |
| 4 | echoed peer monotonic value | optional uint64 |
| 5 | latest authenticated receive sequence | uint32 |

Monotonic values are used only for RTT/diagnostics and have no cross-device clock meaning.

## 8. CAPS_UPDATE (`0x06`)

| Key | Name | Type |
|---:|---|---|
| 1 | update ID | uint32 |
| 2 | profile ID | uint16 |
| 3 | activation sequence | uint32 |
| 4 | target FPS ×100 | uint16 |
| 5 | minimum frame hold ms | uint16 |
| 6 | reason | uint8: 0 calibration, 1 quality-down, 2 stable-up, 3 user, 4 thermal |
| 7 | response | uint8: 0 proposal, 1 accept, 2 reject |

The activation sequence applies to the sender direction named by the frame. Proposal and response use the same update ID.

## 9. BATCH_OFFER (`0x10`)

| Key | Name | Type / bounds |
|---:|---|---|
| 1 | batch UUID | bytes(16) |
| 2 | file count | uint16, 1–1024 |
| 3 | total original bytes | uint64 |
| 4 | files | array, exactly file count |
| 5 | optional sender note | text, max 256 bytes |
| 6 | policy flags | uint32 |

Each file summary map:

| Key | Name | Type / bounds |
|---:|---|---|
| 1 | stream UUID | bytes(16) |
| 2 | sanitized display name | text, 1–255 UTF-8 bytes |
| 3 | original byte size | uint64 |
| 4 | optional MIME hint | text, max 128 ASCII bytes |
| 5 | flags | uint32 |

`file count`, array length, and total byte sum must agree using checked arithmetic.

## 10. BATCH_ACCEPT (`0x11`)

| Key | Name | Type |
|---:|---|---|
| 1 | batch UUID | bytes(16) |
| 2 | decisions | array of decision maps, max 1024 |
| 3 | receiver free bytes | optional uint64; advisory |
| 4 | response flags | uint32 |

Decision map:

| Key | Name | Type |
|---:|---|---|
| 1 | stream UUID | bytes(16) |
| 2 | decision | uint8 |
| 3 | collision policy | uint8 |
| 4 | receiver-resolved display name | optional text, max 255 bytes |
| 5 | rejection reason code | optional uint32 |

Local destination paths are never transmitted.

## 11. MANIFEST (`0x12`)

Canonical CBOR map:

| Key | Name | Type / bounds |
|---:|---|---|
| 1 | manifest version | uint16, value 1 |
| 2 | batch UUID | bytes(16) |
| 3 | stream UUID | bytes(16) |
| 4 | stream ID | uint32, nonzero and equal outer header |
| 5 | sanitized name | text, 1–255 bytes |
| 6 | original length | uint64 |
| 7 | transformed length | uint64 |
| 8 | original SHA-256 | bytes(32) |
| 9 | transformed SHA-256 | bytes(32) |
| 10 | compression ID | uint16 |
| 11 | compression parameters | map; empty for NONE |
| 12 | FEC ID | uint16 |
| 13 | FEC parameters | map; empty for NONE |
| 14 | block size | uint32 |
| 15 | symbol size | uint16 |
| 16 | block count | uint32 |
| 17 | final block logical length | uint32 |
| 18 | optional MIME hint | text, max 128 bytes |
| 19 | optional modification Unix seconds | signed integer |
| 20 | source fingerprint hash | bytes(32) |
| 21 | resume capability hash | bytes(32) |
| 22 | manifest flags | uint32 |

Zstandard parameter map:

| Key | Name | Type |
|---:|---|---|
| 1 | compression level | signed int, reviewed range -5..19 |
| 2 | pledged source size | uint64 |
| 3 | checksum enabled | boolean |

RaptorQ parameter map:

| Key | Name | Type |
|---:|---|---|
| 1 | object transfer length | uint64 |
| 2 | symbol size | uint16 |
| 3 | source blocks | uint8 |
| 4 | sub-blocks | uint16 |
| 5 | symbol alignment | uint8 |

The implementation derives and validates Object Transmission Information through the selected RaptorQ library. Peer-supplied parameters cannot override local memory caps.

`manifest_hash` is SHA-256 over the exact deterministic MANIFEST plaintext bytes.

## 12. DATA (`0x20`) and REPAIR (`0x21`)

Binary layout is repeated here for completeness:

| Offset | Size | Field |
|---:|---:|---|
| 0 | 4 | block index, big-endian |
| 4 | 4 | encoding symbol ID, big-endian |
| 8 | 2 | symbol length, big-endian |
| 10 | 2 | FEC scheme ID, big-endian |
| 12 | 4 | source block logical length, big-endian |
| 16 | N | symbol bytes |

Plaintext length must equal `16 + symbol_length`. Outer stream ID must be nonzero. `DATA` is systematic source content; `REPAIR` is a repair symbol. The `FEC` outer flag is set when FEC ID is nonzero.

## 13. ACK (`0x22`)

Canonical CBOR map:

| Key | Name | Type |
|---:|---|---|
| 1 | ACK epoch | uint32 |
| 2 | reported-at sequence | uint32 |
| 3 | link report | map |
| 4 | streams | array, max 64 per frame |

Link report map:

| Key | Name | Type / bounds |
|---:|---|---|
| 1 | capture FPS ×100 | uint16 |
| 2 | decode FPS ×100 | uint16 |
| 3 | success permille | uint16, 0–1000 |
| 4 | median decode microseconds | uint32 |
| 5 | estimated RTT ms | uint16 |
| 6 | requested profile ID | uint16; zero means none |
| 7 | receive queue depth | uint16 |
| 8 | thermal/load flags | uint32 |

Stream report map:

| Key | Name | Type |
|---:|---|---|
| 1 | stream ID | uint32, nonzero |
| 2 | highest contiguous completed block | uint32; `0xFFFFFFFF` means none |
| 3 | active blocks | array, max 16 |
| 4 | verified logical bytes | uint64 |
| 5 | stream flags | uint32 |

Active-block map:

| Key | Name | Type |
|---:|---|---|
| 1 | block index | uint32 |
| 2 | unique symbol count | uint32 |
| 3 | decode state | uint8 |
| 4 | requested additional repair symbols | uint16 |
| 5 | optional missing-source bitmap | bytes, max 512 |

ACK is replaceable state. If reports exceed the frame budget, rotate active streams/blocks while retaining the least-progressed item.

## 14. FLOW (`0x23`)

| Key | Name | Type |
|---:|---|---|
| 1 | operation | uint8 |
| 2 | target stream ID | uint32; zero for all |
| 3 | request ID | uint32 |
| 4 | value | optional uint64 |
| 5 | profile ID | optional uint16 |
| 6 | reason/error code | optional uint32 |
| 7 | text detail | optional text, max 128 bytes and non-sensitive |

Operation registry:

| Value | Operation | Value meaning |
|---:|---|---|
| 0 | pause stream | none |
| 1 | resume stream | none |
| 2 | pause all | none |
| 3 | resume all | none |
| 4 | set target FPS | FPS ×100 |
| 5 | request profile | profile ID field |
| 6 | low disk | remaining bytes |
| 7 | receiver busy | suggested pause ms |

## 15. FIN (`0x30`)

| Key | Name | Type |
|---:|---|---|
| 1 | stream UUID | bytes(16) |
| 2 | manifest hash | bytes(32) |
| 3 | original SHA-256 | bytes(32) |
| 4 | transformed SHA-256 | bytes(32) |
| 5 | original length | uint64 |
| 6 | transformed length | uint64 |
| 7 | sender monotonic completion ms | uint64 |
| 8 | final repair epoch | uint32 |

## 16. FIN_ACK (`0x31`)

| Key | Name | Type |
|---:|---|---|
| 1 | stream UUID | bytes(16) |
| 2 | manifest hash | bytes(32) |
| 3 | status | uint8 |
| 4 | verified original SHA-256 | optional bytes(32) |
| 5 | committed logical bytes | uint64 |
| 6 | error code | optional uint32 |
| 7 | receiver commit monotonic ms | uint64 |

The final local path is not transmitted.

## 17. CANCEL (`0x32`)

| Key | Name | Type |
|---:|---|---|
| 1 | cancel scope | uint8: 0 stream, 1 batch, 2 session |
| 2 | stream ID | uint32; zero unless stream scope |
| 3 | batch UUID | optional bytes(16) |
| 4 | reason code | uint32 |
| 5 | keep-partial request | boolean; receiver policy remains authoritative |

## 18. ERROR (`0x33`)

| Key | Name | Type / bounds |
|---:|---|---|
| 1 | stable error code | uint32 |
| 2 | scope | uint8: 0 frame, 1 stream, 2 batch, 3 session |
| 3 | stream ID | uint32 |
| 4 | related sequence | optional uint32 |
| 5 | retryable | boolean |
| 6 | safe detail code | optional uint32 |
| 7 | safe user message key | optional text, max 64 ASCII bytes |

Never transmit local paths, OS usernames, stack traces, source filenames beyond previously accepted sanitized metadata, or arbitrary exception strings.

## 19. RESUME_OFFER (`0x34`)

| Key | Name | Type / bounds |
|---:|---|---|
| 1 | resume epoch | uint32 |
| 2 | entries | array, max 64 |
| 3 | sender flags | uint32 |

Entry map:

| Key | Name | Type |
|---:|---|---|
| 1 | journal UUID | bytes(16) |
| 2 | stream UUID | bytes(16) |
| 3 | manifest hash | bytes(32) |
| 4 | resume capability | bytes(32), sensitive |
| 5 | source fingerprint hash | bytes(32) |
| 6 | current source length | uint64 |
| 7 | completed block ranges | array of `[start uint32, count uint32]`, max 256 |
| 8 | verified transformed bytes | uint64 |
| 9 | operation | uint8: 0 continue-send, 1 continue-receive |

The capability is parsed into a secret type and never logged. The fresh session and SAS must already be established.

## 20. RESUME_ACCEPT (`0x35`)

| Key | Name | Type |
|---:|---|---|
| 1 | resume epoch | uint32 |
| 2 | decisions | array, max 64 |
| 3 | receiver flags | uint32 |

Decision map:

| Key | Name | Type |
|---:|---|---|
| 1 | stream UUID | bytes(16) |
| 2 | decision | uint8: 0 reject, 1 accept, 2 restart-zero |
| 3 | reconciled completed ranges | array of `[start, count]`, max 256 |
| 4 | verified transformed bytes | uint64 |
| 5 | error code | optional uint32 |

Ranges must be sorted, nonoverlapping, within manifest block count, and checked for addition overflow.

## 21. Stable numeric error registry

Wire `ERROR` uses numeric codes. Application-facing text remains localizable. Initial registry:

| Hex | Name |
|---:|---|
| `0x0001` | bad magic |
| `0x0002` | bad header CRC |
| `0x0003` | bad frame CRC |
| `0x0004` | unsupported version |
| `0x0005` | unsupported frame |
| `0x0006` | frame too large |
| `0x0007` | session mismatch |
| `0x0008` | replay |
| `0x0009` | authentication failed |
| `0x000A` | nonce collision |
| `0x000B` | SAS rejected |
| `0x0010` | manifest invalid |
| `0x0011` | storage full |
| `0x0012` | storage I/O |
| `0x0013` | FEC decode |
| `0x0014` | digest mismatch |
| `0x0015` | user cancelled |
| `0x0016` | timeout |
| `0x0017` | resume authentication |
| `0x0018` | resume state |
| `0x00FF` | internal failure |

Unknown peer error codes are displayed as a generic peer failure while retaining the numeric value in redacted diagnostics.

## 22. Validation order

For an encrypted frame:

1. enforce outer decoded-symbol and frame-size caps;
2. parse and CRC-check the fixed header;
3. validate version, type, flags, session, sequence/replay candidate, and payload length;
4. AEAD-authenticate using the exact 48-byte header as AAD;
5. only after authentication, update replay state;
6. parse the frame-specific binary or deterministic CBOR plaintext;
7. validate all enum, count, arithmetic, local policy, and state-machine constraints;
8. dispatch a typed domain command.

Do not parse attacker-controlled ciphertext as CBOR before authentication.

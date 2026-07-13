# 05. Security and Threat Model

## 1. Security objectives

The design protects:

- confidentiality of file content and filenames after pairing;
- integrity and authenticity of optical protocol frames;
- endpoint agreement on one ephemeral session;
- final byte-level correctness of received files;
- local filesystem safety;
- privacy of logs and diagnostics.

The design does not claim to hide that a transfer is occurring. Animated QR symbols are visibly observable.

## 2. Assets

| Asset | Required protection |
|---|---|
| Source file bytes | confidentiality and integrity |
| Filename and metadata | confidentiality after encrypted session begins |
| Session keys | confidentiality, limited lifetime |
| Destination filesystem | path safety and atomicity |
| Transfer journal | integrity and metadata minimization |
| User decision | no silent incoming transfer by default |
| Logs | no payload or sensitive path disclosure |

## 3. Adversaries

### A1. Passive optical observer

An attacker records both laptop screens with another camera.

Mitigation: file data, manifests, acknowledgements, and completion frames are encrypted after X25519 key agreement. A recording contains ciphertext and public handshake values.

### A2. Frame injector

An attacker displays crafted QR symbols within the receiving camera's view.

Mitigation: strict parser bounds, session identifier checks, replay window, header/frame CRC for early rejection, and AEAD authentication.

### A3. Active relay or man-in-the-middle

An attacker relays and substitutes handshake frames between devices.

Mitigation: six-digit short authentication string derived from the transcript and confirmed on both devices. The code must be compared by users. Six decimal digits provide limited but meaningful human-verification strength; repeated failed pairing attempts must be rate-limited and visibly reported.

### A4. Malicious sender

A paired sender offers dangerous names, huge lengths, decompression bombs, malformed FEC parameters, or corrupted data.

Mitigation: manifest validation, destination approval, checked arithmetic, path sanitization, size and disk-space policy, compression-output limits, block limits, FEC limits, final digest, and atomic commit.

### A5. Malicious camera input against native decoder

Arbitrary images target the barcode library or image conversion path.

Mitigation: current dependency versions, bounded image dimensions, dedicated worker isolation, fuzzing of protocol bytes, sanitizer CI for native paths where feasible, and no unsafe Rust outside reviewed FFI modules.

### A6. Local unprivileged process

A local process attempts to read temporary files, journals, or logs.

Mitigation: restrictive local permissions, sensitive-data minimization, no plaintext frame logs, temporary directory control, and cleanup. The design cannot fully protect source or destination data from another process running with the same or higher user privileges.

### A7. Compromised endpoint

One laptop is already compromised.

This is out of scope. End-to-end optical encryption cannot protect files after decryption on a compromised endpoint.

## 4. Trust boundaries

```mermaid
flowchart LR
    FILE[Local source file] --> CORE[Trusted Rust core]
    CORE --> CRYPTO[Crypto boundary]
    CRYPTO --> QR[Untrusted visible QR medium]
    QR --> CAMERA[Untrusted camera pixels]
    CAMERA --> DECODER[Native decoder boundary]
    DECODER --> PARSER[Strict protocol parser]
    PARSER --> CORE
    CORE --> TEMP[Protected partial storage]
    TEMP --> FINAL[Committed destination]
    UI[WebView UI] <--> IPC[Restricted Tauri IPC]
    IPC <--> CORE
```

The camera, optical medium, decoded bytes, peer metadata, filenames, filesystem errors, and WebView messages are untrusted inputs.

## 5. Cryptographic construction

### 5.1 Primitives

- X25519 for ephemeral Diffie-Hellman;
- SHA-256 for transcript and file digests;
- HKDF-SHA-256 for key schedule;
- HMAC-SHA-256 for SAS derivation;
- ChaCha20-Poly1305 for frame authenticated encryption.

Implement using maintained cryptographic crates. Do not implement primitives manually.

### 5.2 Ephemeral keys

Each pairing generates a new X25519 private key from the operating system CSPRNG. Private keys are never persisted. Session resumption performs a fresh key exchange and fresh SAS confirmation rather than reusing an old traffic key. Continuity of restart state is proven with a per-stream resume capability derived in the original session.

### 5.3 Transcript binding

The negotiated protocol version, endpoint nonces, ephemeral public keys, capabilities, role ordering, and session identifier are included in the transcript hash. This prevents downgrade or capability substitution from being invisible to the SAS.

### 5.4 Directional keys

Separate keys and nonce prefixes are derived for A→B and B→A. A role error would therefore cause authentication failure rather than nonce/key reuse.

### 5.5 Nonce management

Nonce format:

```text
nonce_prefix[4] || sequence_be[8]
```

Sequence begins at one and never repeats. The session actor is the sole owner of sequence allocation. Frames are encoded only after sequence reservation. A failed display does not permit re-encrypting different plaintext under the same sequence; retransmission repeats the already produced ciphertext or uses a new sequence with the retransmit flag.

### 5.6 Replay protection

Maintain:

- highest authenticated sequence;
- bitmap for the previous 4096 sequence numbers;
- duplicate acceptance only for metrics, never reprocessing;
- rejection of sequences too old for the window.

HELLO replay cannot establish a session alone because the local ephemeral key and nonce are fresh.

## 6. SAS confirmation policy

Default sequence:

1. derive provisional keys;
2. show six-digit code on both devices;
3. users compare and confirm independently;
4. send encrypted `KEY_CONFIRM`;
5. accept batch offers only after both confirmations.

The UI must not state "secure" before confirmation. It may state "encrypted, not yet verified" during the provisional stage.

Trusted-device mode, if later implemented, requires persistent device identity and a separate threat-model revision. It is not part of the initial release.

## 7. Metadata confidentiality

HELLO may reveal:

- protocol support;
- optical codec support;
- implementation capability limits;
- optional device label.

The device label should be generic by default and must not expose username, hostname, or organization automatically. Filenames and file sizes are sent only after encryption. A passive observer can still estimate traffic duration and QR rate.

## 8. File safety

### 8.1 Path rules

Reject or sanitize:

- `..` path components;
- absolute paths;
- drive prefixes and UNC roots;
- Windows reserved device names;
- trailing dots/spaces where unsafe;
- control characters;
- alternate data stream separators;
- empty names;
- names exceeding configured byte limits.

Store only the sanitized basename in release 1.

### 8.2 Atomic commit

Incoming data is written under an application-owned partial name, for example:

```text
<destination>/.otx-part-<stream-uuid>
```

The file is renamed to its final collision-resolved name only after all digest checks pass. The partial file must not be executed or automatically opened.

### 8.3 Compression safety

Before decompression:

- original declared size must fit policy and available storage;
- decompressor output is limited to declared original size;
- additional output is an error;
- too-short output is an error;
- compression ratio above a configured threshold can require user confirmation;
- decompression occurs in a streaming path.

## 9. Local secret handling

- keys are held in dedicated types with zeroization on drop where practical;
- keys are never cloned for UI messages;
- debug formatting for key types is prohibited or redacted;
- crash dumps may contain process memory; high-security deployments must configure OS dump policy separately;
- the application does not persist traffic keys;
- clipboard use for SAS or keys is prohibited.


## 9.1 Restart-resume credential handling

A restart-resume capability is distinct from a session traffic key but is still a bearer credential. The sender persists it only through the `ResumeSecretStore` platform adapter. The Windows implementation uses current-user DPAPI protection. The journal stores an opaque secret reference plus a capability hash; the receiver stores only the hash.

Security properties and limits:

- the capability cannot decrypt recorded frames or files;
- it is presented only after a fresh encrypted session and SAS confirmation;
- it proves continuity of the prior sender journal, not a general permanent device identity;
- compromise of the local user account or protected secret store is within the local-compromise limitation;
- loss of the protected capability disables restart resume but does not damage the partial file;
- successful completion, cancellation, or user cleanup deletes the protected capability.

Long-term trusted-device identity remains out of scope. Resume UI must never label the peer as permanently trusted.

## 10. Tauri security boundary

- define minimal capabilities for each window;
- the frontend cannot read arbitrary files directly;
- file selection occurs through approved dialogs and returns controlled handles/paths to Rust;
- all transfer actions validate current application state;
- commands are typed and narrow;
- bulk camera frames use channels, not unrestricted event payloads;
- remote content is never loaded into the main WebView;
- Content Security Policy forbids remote scripts and network origins;
- production developer tools are disabled where supported.

## 11. Network isolation

Default production behavior:

- no HTTP client dependency in core transfer crates;
- no update check unless a separate update-enabled distribution is built or the user explicitly enables it;
- CSP disallows remote connections;
- no telemetry endpoints;
- no DNS dependency;
- functional tests run with outbound network blocked.

A future updater is outside the transfer trust boundary and must not operate during an active session.

## 12. Logging policy

### Allowed at INFO

- session state transitions using random local session alias;
- camera backend and non-sensitive format;
- frame counts and aggregate failure categories;
- transfer size class, not filename;
- stable error codes;
- version and platform.

### Debug-only, still redacted

- stream identifier;
- block number;
- sequence number;
- timing and queue metrics;
- codec profile.

### Prohibited

- raw QR bytes;
- ciphertext dumps in production logs;
- plaintext payload;
- keys, nonces, shared secrets;
- full local paths;
- filenames unless the user explicitly includes them in a support package;
- camera preview images.

## 13. Abuse and policy considerations

The product is a general data-transfer tool. Documentation must not market it as a mechanism to bypass organizational controls. Operators are responsible for authorization to transfer data. Enterprise deployments may require administrator policy to disable receive, restrict destinations, or log transfer approvals without logging content.

## 14. Security validation gates

Before public release:

- protocol parser fuzzing runs continuously;
- cryptographic test vectors are committed;
- dependency advisory scan passes;
- `cargo deny` license and source checks pass;
- no secrets appear in logs under integration tests;
- replay, wrong-key, wrong-role, modified-header, modified-ciphertext, and sequence-wrap tests pass;
- path traversal and decompression-limit tests pass;
- an external security review is strongly recommended before claims beyond ordinary application security.

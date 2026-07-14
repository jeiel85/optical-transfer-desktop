# otx-transfer-demo

A minimal, genuinely working, end-to-end OTX file transfer between two local processes — real
enough to actually run and verify, small enough to build without the tooling this sandbox was
originally missing.

## Why this exists

`docs/08_IMPLEMENTATION_GOALS.md` Goals 1–8 built and unit/integration-tested every layer of the
OTX protocol (frame codec, crypto, session handshake, batch/manifest negotiation, block transfer,
compression, RaptorQ FEC, storage/journal) and a desktop UI scaffold — but no single binary ever
wired all those layers together into something a user could run and watch actually send a file.
This crate is that assembly.

It was originally built with a named-pipe transport standing in for camera+QR, because at the
time `otx-codec-qr` (via the `zxing-cpp` crate) could not link an actual binary in this sandbox: the
GNU/mingw substitute toolchain used here (no MSVC Build Tools were installed) links the bundled
ZXing-C++ core's `libc++`-ABI objects inconsistently. **That blocker is resolved as of 2026-07-14**:
Visual Studio 2026 Community (real MSVC Build Tools) is now installed in this sandbox, and
`otx-codec-qr`/`otx-camera` both compile and link cleanly under the real pinned
`x86_64-pc-windows-msvc` toolchain — see `--data-plane optical` below. The GNU/mingw toolchain still
cannot link either crate (unchanged, and irrelevant now that real MSVC is available); prefer MSVC
for anything touching `otx-codec-qr`/`otx-camera`/this crate.

Everything above the transport layer — `otx-crypto`, `otx-session`, `otx-protocol`'s CBOR/binary
payload codecs, `otx-transfer`, `otx-fec`, `otx-storage` — is the exact same code exercised by this
workspace's test suite in both transport modes, not a reimplementation or a mock.

### Two transport modes

- **`--data-plane pipe`** (default): every frame, including `DATA`/`REPAIR`, travels over two
  named pipes. No camera, no display, no MSVC required (links under the GNU/mingw substitute too).
  Fully automatable and verified by two real local processes (see below).
- **`--data-plane optical`**: `DATA`/`REPAIR` frames travel over a *real* camera + a *real* live QR
  display window (`crate::optical`); every other frame type (`HELLO`/`KEY_CONFIRM`/`BATCH_OFFER`/
  `BATCH_ACCEPT`/`MANIFEST`/`FIN`/`FIN_ACK`) still uses the named pipe. This is a deliberate
  **hybrid**, not the full duplex optical link the real product describes: a genuine simultaneous
  duplex optical link needs a camera *and* a screen on *both* ends, facing each other — this
  sandbox is one physical machine with one camera and one screen, which cannot show its own
  outgoing frames and read the peer's incoming frames through the same optical medium at once.
  Requires the real MSVC toolchain (see "Building under MSVC" below) and a **physical** second
  screen or device positioned so the receiver's camera can actually see it — a laptop's built-in
  webcam faces the user, the same general direction as its own screen, and cannot see its own
  display. This part needs a human physically arranging a camera and a screen to face each other;
  it cannot be automated from a terminal alone.

## What's real

- **Transport framing**: `otx_protocol::encode_frame`/`decode_frame`, the real 48-byte OTX/1
  header, the real CRC-32 checks.
- **Handshake**: real `X25519` ephemeral key generation, `otx_session::handshake`'s role election
  and session-ID derivation, `otx_crypto`'s HKDF key schedule and HMAC-based SAS computation, real
  `ChaCha20Poly1305` AEAD sealing/opening via `otx_session::secure_handshake::SecureMaterial`.
- **Verification code**: printed on both processes; you (or one person running both terminals)
  must actually type `y` after comparing them, on *both* sides, or the transfer aborts — this is
  not stubbed out or auto-confirmed.
- **Batch/manifest negotiation**: `otx_transfer::BatchCoordinator`/`build_batch_accept`, the real
  CBOR `BATCH_OFFER`/`BATCH_ACCEPT`/`MANIFEST` payload codecs.
- **Compression**: `otx_transfer::compression`'s real sampling and Zstandard streaming — a file is
  only compressed if sampling shows it is genuinely worth it.
- **Forward error correction**: every block is genuinely split and `RaptorQ`-encoded
  (`otx_fec`/`otx_transfer::fec_block`), carried as real `DATA` frames using the wire-format
  `DataSymbolPayload` binary codec (`docs/03_PROTOCOL_SPECIFICATION.md` §11), and decoded back by
  the receiver.
- **Storage/completion**: `otx_storage::FilesystemReceiveStorage` and `otx_transfer::FileReceiver`
  commit the file for real, and the receiver decompresses (if compression was used) and reports a
  digest/length that must match the sender's `FIN` claim before acknowledging.
- **Optical codec and camera (`--data-plane optical` only)**: `otx_codec_qr::QrCodec` (the real
  ZXing-C++-backed codec) genuinely renders each `DATA`/`REPAIR` frame's exact wire bytes as a QR
  code in a live window and genuinely decodes them back from `otx_camera`'s real
  `NokhwaCameraBackend` capture stream — see `src/optical.rs`. Proven at the codec-layer with a real
  full-size encrypted `DATA` frame (`optical::tests::a_full_size_data_frame_round_trips_through_the_qr_codec`,
  run under the real MSVC release build); the full live camera-reads-a-real-screen path needs a
  human to physically position a camera and a screen (see "Two transport modes" above).

Verified by actually running two processes against each other in the same sandbox this was built
in (see the commands below): a 2 MiB highly-compressible file (compressed path, 1 block) and a 3 MB
random file (uncompressed path, 12 blocks) both transferred and matched the source byte-for-byte
(`cmp`/`sha256sum`); rejecting the verification code on one side aborts the transfer on both
without committing anything.

## Deliberate simplifications from the real product

- **Transport**: `--data-plane pipe` (default) carries every frame over two local named pipes, not
  camera + QR + display. `--data-plane optical` carries `DATA`/`REPAIR` over a real camera + QR
  display, but every other frame type still uses the named pipe (see "Two transport modes" above
  for why — a genuine full-duplex optical link needs a camera and screen on *both* ends).
- **One file, one direction, per run**: matches `docs/08_IMPLEMENTATION_GOALS.md` Goal 5's own
  original one-way scope; the real product's duplex batch/multi-file support already exists and is
  tested in `otx-transfer` (`BatchCoordinator`, `FecBlockSender`/`FecBlockReceiver`), just not
  exercised through *this* binary's two-role CLI.
- **No `HELLO_ACK`/codec-profile negotiation** (`docs/03_PROTOCOL_SPECIFICATION.md` §8): this demo
  has exactly one hardcoded "profile" (no optical codec at all), so both sides derive the
  `negotiated_capabilities` transcript bytes identically without a round trip. See
  `src/handshake.rs`.
- **AEAD associated data**: the real system authenticates the literal 48-byte wire header
  alongside each frame. This demo authenticates the same *logical* fields (session ID, frame type,
  sequence) computed identically by both sides, not the literal header bytes. See `src/aad.rs` for
  the full reasoning — the security direction is the same (tampered/misrouted ciphertext still
  fails authentication), the scope is narrower (doesn't also bind `flags`/`stream_id`).
- **No `ACK`/repair-request loop**: a named pipe never drops bytes, so every systematic symbol
  always arrives and no block ever needs a repair symbol. `RaptorQ` encoding/decoding still runs
  for real on every block; only the "receiver asks for more repair symbols" feedback path (already
  covered by `crates/otx-transfer/tests/fec_block_transfer.rs`) has nothing to do here.
- **No resume/restart capability**: `resume_capability_hash` is a fixed placeholder value, not a
  real `otx_storage::ResumeSecretStore`-derived capability — this demo doesn't exercise Goal 7's
  restart-resume flow (already covered by `crates/otx-storage`/`crates/otx-transfer`'s own tests).
  `source_fingerprint_hash` *is* real (`otx_storage::FileFingerprint::compute`).
- **No replay window**: sequence numbers increment per direction but aren't checked against a
  sliding replay window (`otx_session::replay`, already tested elsewhere) — a fresh process pair
  has nothing to replay against.

## Running it (`--data-plane pipe`, default)

Build once, then run each role in its own terminal (the `listen` side must start first):

```sh
cargo build -p otx-transfer-demo
```

```text
# Terminal A
otx-transfer-demo --role listen --pipe-name otx-demo --receive-dir C:\out

# Terminal B
otx-transfer-demo --role dial --pipe-name otx-demo --send C:\path\to\file.bin
```

Both terminals print a six-digit verification code; confirm on both only if they match. On
success, the receiving side's `--receive-dir` contains the file, verified byte-for-byte against
the sender's digest.

## Building under MSVC (required for `--data-plane optical`)

`otx-codec-qr`/`otx-camera` need the real MSVC toolchain, and specifically a **release** build —
a `dev`-profile build fails to link with `LNK2001`/`LNK2019` errors on CRT allocator symbols
(`_CrtDbgReport`, `_malloc_dbg`, ...), because `zxing-cpp`'s bundled native build links the debug
CRT (`/MDd`) while a `dev`-profile Rust build here links the release CRT. This is a debug/release
CRT mismatch specific to how the `cmake`-based build script picks its CMake config, not a defect in
the code; always use `--release` for anything touching this crate on this toolchain:

```text
"C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvarsall.bat" x64
cargo +1.97.0-x86_64-pc-windows-msvc build --release -p otx-transfer-demo
```

## Running it (`--data-plane optical`)

```text
# Terminal A (receiver: needs a camera; find its id with `camera-probe list`)
otx-transfer-demo --role listen --pipe-name otx-demo --data-plane optical --camera "<camera id>" --receive-dir C:\out

# Terminal B (sender: opens a live QR display window)
otx-transfer-demo --role dial --pipe-name otx-demo --data-plane optical --send C:\path\to\small-file.bin
```

The handshake and SAS confirmation still happen over the named pipe exactly as above. Once the
transfer starts, Terminal B's window shows a live sequence of QR codes (each held on screen for
~400 ms) and Terminal A's camera must actually be able to see that window for the transfer to
complete — a laptop's built-in webcam faces the user, not its own screen, so this genuinely needs a
second screen or device (e.g., holding a phone showing the sender's window up to the camera, or an
external webcam aimed at a monitor) positioned by a person. Use a small test file (a few KB to
tens of KB): the optical data plane uses a much smaller block/symbol size than the pipe transport
(one displayed frame per `RaptorQ` symbol, ~400 ms each), so a multi-megabyte file would take
impractically long to watch through.

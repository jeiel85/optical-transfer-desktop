# OTX/1 Test Vectors

These vectors are normative for the initial implementation unless a protocol ADR changes the
corresponding specification. The generator is deliberately independent from the Rust code so that
an implementation cannot accidentally validate itself with the same bug.

- `handshake-vector-001.json`: role ordering, session ID, X25519 shared secret, HKDF output, direction keys, nonce prefixes, resume-binding key, and SAS.
- `frame-vector-001-hello.json`: deterministic HELLO CBOR, fixed header, and CRC values.
- `frame-vector-002-key-confirm.json`: AEAD associated data, nonce, ciphertext/tag, and final KEY_CONFIRM frame.
- `frame-vector-003-rejections.json`: one-bit mutation rejection cases, including CRC-repaired AAD/ciphertext/tag changes that must fail specifically at AEAD authentication.
- `frame-vector-004-keepalive.json`: encrypted priority control frame with deterministic KEEPALIVE CBOR.
- `frame-vector-005-data.json`: encrypted fixed-layout DATA source symbol.
- `frame-vector-006-ack.json`: encrypted ACK with link and active-block reports.
- `.bin` files: exact binary frames for parser fixtures.
- `generate_vectors.py`: independent generator used to reproduce the committed values.

The private keys in the vectors are public test material and must never be reused in the product.
Rust tests must read the committed JSON/binary files and compare intermediate values—not only final
decryption. Every encrypted vector must also be tested with modified header, ciphertext, tag, and
outer CRC bytes. The CRC-repaired mutations prevent a checksum failure from masking an AEAD bug.

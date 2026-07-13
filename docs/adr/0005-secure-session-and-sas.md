# ADR 0005: Ephemeral secure session with human SAS verification

- Status: Accepted
- Date: 2026-07-13

## Context

An optical link can be observed or actively relayed. Encryption without endpoint authentication remains vulnerable to a man-in-the-middle attack.

## Decision

Use ephemeral X25519, transcript-bound HKDF-SHA256, independent ChaCha20-Poly1305 direction keys/nonces, and a six-digit short authentication string shown on both endpoints. The user must confirm equality before the session becomes established.

## Consequences

- Pairing requires a deliberate human confirmation.
- Six digits are not a standalone password; their security depends on transcript binding and users comparing both displays.
- Long-term identity/pairing convenience may be added only through a future ADR.

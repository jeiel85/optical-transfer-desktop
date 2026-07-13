# ADR 0004: Symmetric startup with deterministic role election

- Status: Accepted
- Date: 2026-07-13

## Context

Both laptops may start at the same time. Requiring the user to select sender/server roles complicates pairing and prevents simultaneous bidirectional transfer.

## Decision

Both endpoints emit HELLO frames. A lexicographic comparison of fresh nonce/public-key/instance-nonce tuples deterministically assigns Role A and Role B. Role affects key direction and scheduler tie-breaking only, not product capability.

## Consequences

- No race-dependent role assignment.
- Collision is explicitly detected and restarts with new entropy.
- Test vectors must prove both endpoints derive identical ordering and session ID.

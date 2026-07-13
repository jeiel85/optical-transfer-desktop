# ADR 0006: Streaming block storage and atomic commit

- Status: Accepted
- Date: 2026-07-13

## Context

The product must transfer large files without whole-file memory use and must never expose corrupted output as complete.

## Decision

Transform and transmit files as bounded blocks. Receive into controlled partial storage, verify transformed and original digests, then atomically commit to the final destination. Resume checkpoints occur only at verified block boundaries.

## Consequences

- More storage/journal complexity than an in-memory demo.
- Predictable memory use and safe crash/cancellation behavior.
- Filesystem-specific atomicity and durability must be tested.

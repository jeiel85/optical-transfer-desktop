# ADR 0007: RaptorQ behind a generic FEC adapter

- Status: Accepted
- Date: 2026-07-13

## Context

Camera links lose complete frames. Selective retransmission alone can generate excessive reverse-channel traffic and stalls.

## Decision

Use systematic source symbols followed by RaptorQ repair symbols for production bulk blocks. Wrap the implementation behind `FecFactory`, `BlockEncoder`, and `BlockDecoder`. Small files may negotiate no FEC.

## Consequences

- Recovery can continue despite erasures without naming every lost symbol.
- Memory and CPU caps are mandatory for untrusted manifests.
- The adapter permits replacement if interoperability or maintenance becomes unacceptable.

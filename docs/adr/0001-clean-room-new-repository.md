# ADR 0001: Clean-room new repository

- Status: Accepted
- Date: 2026-07-13

## Context

Existing screen-to-camera projects demonstrate useful ideas, but none matches the required Windows-first duplex product, security model, streaming storage, recovery, UI, and dependency policy. QRTransfer also has licensing and proprietary SDK concerns for direct adoption.

## Decision

Create a new repository and independently specify OTX/1. Reuse only dependencies whose licenses are explicitly approved. Prior art may inform behavior and tests, but copied implementation must have a traceable license and attribution.

## Consequences

- More initial engineering than a demo fork.
- Clear ownership of protocol, product architecture, and release quality.
- No hidden inheritance of an unsuitable UI, SDK, or storage model.

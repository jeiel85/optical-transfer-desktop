# ADR 0003: Optical codec plug-in boundary

- Status: Accepted
- Date: 2026-07-13

## Context

Standard QR maximizes interoperability and implementation confidence but may not reach desirable throughput. High-density codecs such as libcimbar have different dependencies and licensing.

## Decision

Define `OpticalCodec` and negotiate codec profiles. Ship standard QR first through ZXing-C++. Treat any high-speed codec as a later adapter rather than modifying session/storage architecture.

## Consequences

- Slightly more abstraction during initial implementation.
- Protocol and transfer logic remain independent of QR-specific APIs.
- A future codec requires separate calibration, security review, performance evidence, and license review.

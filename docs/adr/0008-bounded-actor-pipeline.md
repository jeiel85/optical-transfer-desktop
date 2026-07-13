# ADR 0008: Bounded actor and pipeline architecture

- Status: Accepted
- Date: 2026-07-13

## Context

Camera capture, decode, protocol scheduling, crypto, FEC, storage, and UI all run at different rates. Unbounded queues would increase latency and memory during blur, obstruction, or slow disks.

## Decision

Give each long-lived subsystem a single owner task and communicate through bounded channels. Capture queues drop stale frames. Control traffic has strict priority over bulk traffic. State is published as immutable snapshots.

## Consequences

- Backpressure and drop policies must be explicit for every channel.
- Easier lifecycle/cancellation reasoning.
- Metrics must expose queue depth, dropped frames, and scheduler delay.

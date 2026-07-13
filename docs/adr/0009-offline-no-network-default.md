# ADR 0009: Offline product with no network capability by default

- Status: Accepted
- Date: 2026-07-13

## Context

The product's value includes operation across air-gapped or restricted machines. Hidden network behavior would undermine trust and deployment eligibility.

## Decision

The shipping baseline requests no network capability and contains no telemetry, ads, login, remote configuration, cloud storage, or automatic update request. Any future updater is a separately reviewed, explicit feature/build variant.

## Consequences

- Updates are initially manual/offline.
- CSP and Tauri capabilities are narrowly scoped.
- Dependency features that initiate network access are prohibited.

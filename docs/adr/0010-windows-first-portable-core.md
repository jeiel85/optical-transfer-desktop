# ADR 0010: Windows-first product, portable core

- Status: Accepted
- Date: 2026-07-13

## Context

The immediate use case is two Windows 11 laptops. Attempting equal platform support from day one would delay hardware validation, while tightly coupling the core to Windows would make later ports expensive.

## Decision

Certify Windows 11 x64 first. Keep protocol, crypto, FEC, transfer, storage policy, and virtual tests platform-neutral. Place camera, display behavior, notifications, paths, and installer work behind platform adapters.

## Consequences

- macOS/Linux are explicitly not first-release claims.
- Windows Media Foundation may be required if the cross-platform camera layer is insufficient.
- Core CI runs on more than one OS even before full product certification.

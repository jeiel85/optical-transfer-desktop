# ADR 0002: Rust core with Tauri 2 and React

- Status: Accepted
- Date: 2026-07-13

## Context

The application needs native camera access, concurrent frame processing, streaming file I/O, native library integration, a polished desktop UI, and future cross-platform support.

## Decision

Use Rust for protocol, session, camera, codec, cryptography, FEC, and storage. Use Tauri 2 as the desktop shell and React + TypeScript for presentation and user interaction.

## Consequences

- Native C/C++ dependencies require an audited build chain.
- Frontend remains replaceable because it receives domain snapshots rather than owning transfer logic.
- Camera images must not be serialized through ordinary Tauri JSON IPC.

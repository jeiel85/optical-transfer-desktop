# 13. Risk Register

## 1. Scoring

Probability and impact are rated 1–5. Initial score is probability × impact. Residual score is reassessed after mitigation evidence.

## 2. Active risks

| ID | Risk | P | I | Score | Mitigation / evidence gate |
|---|---|---:|---:|---:|---|
| R-001 | Built-in cameras cannot decode dense QR reliably | 4 | 5 | 20 | conservative profiles, calibration, ROI, adaptive rate, hardware matrix, optional external webcam guidance |
| R-002 | Standard QR throughput is lower than user expectation | 5 | 4 | 20 | publish measured rates, compression, RaptorQ, optimize density/rate, later specialized codec |
| R-003 | Display/camera timing aliasing causes periodic loss | 4 | 4 | 16 | hold-time calibration, jitter adjustment, duplicate-tolerant protocol |
| R-004 | Nokhwa backend has platform/device bugs | 3 | 5 | 15 | adapter isolation, compatibility tests, fallback backend plan |
| R-005 | Native ZXing build complicates Windows packaging | 3 | 4 | 12 | official bundled Rust wrapper, CI clean builds, CMake/MSVC prerequisites, cached CI artifacts only as optimization |
| R-006 | Native image decoder vulnerability | 2 | 5 | 10 | updates, input bounds, fuzz/corpus tests, sanitizer jobs, process isolation considered if evidence warrants |
| R-007 | RaptorQ configuration consumes excessive memory | 3 | 4 | 12 | reviewed parameter table, active-block cap, benchmarks, reject peer arbitrary values |
| R-008 | Six-digit verification is skipped by users | 3 | 5 | 15 | mandatory default confirmation, clear UI, no “verified” label before both confirm |
| R-009 | Passive recording leaks metadata/timing | 4 | 2 | 8 | encrypt names/content, generic device label, document traffic-analysis limitation |
| R-010 | User expects operation with window hidden | 3 | 3 | 9 | explain display is transmitter, prevent accidental close, no misleading tray continuation |
| R-011 | Large-file pre-hash delays start | 4 | 2 | 8 | progress during preparation, pipelined option, threshold policy |
| R-012 | Resume metadata becomes inconsistent after crash | 3 | 4 | 12 | block-boundary journal, atomic replacement, integrity checksum, restart tests |
| R-013 | Destination path attack or reserved filename | 2 | 5 | 10 | basename-only release, sanitizer corpus, containment checks, atomic partial names |
| R-014 | Decompression bomb or declared-size abuse | 2 | 5 | 10 | output cap, size policy, disk preflight, streaming decompression |
| R-015 | Simultaneous bidirectional traffic starves control | 3 | 4 | 12 | strict priority, ACK coalescing, deficit round robin, queue pressure tests |
| R-016 | DPI scaling blurs QR | 4 | 4 | 16 | physical-pixel calculation, integer module scaling, scaling matrix tests |
| R-017 | Camera cannot be released/reopened | 3 | 3 | 9 | ownership thread, explicit stop, compatibility record, fallback/restart guidance |
| R-018 | Public naming collides with another product | 3 | 2 | 6 | working title only; conduct trademark/domain/package search before branding |
| R-019 | License obligation missed in native/transitive dependency | 2 | 5 | 10 | cargo-deny, notices, SBOM, lockfile review, MPL isolation |
| R-020 | Scope grows into mobile/high-speed modes before base correctness | 4 | 4 | 16 | sequential goal gates, no Goal 10 work before stable standard QR release |
| R-021 | Hidden network traffic undermines air-gap claim | 2 | 5 | 10 | default no updater/telemetry, CSP, packet-capture release test |
| R-022 | Local malware reads plaintext/temp files | 3 | 4 | 12 | permissions/minimization, document endpoint compromise out of scope |
| R-023 | Hardware throughput tests are noisy/flaky | 4 | 3 | 12 | repeated distributions, controlled fixtures, no single-run gate |
| R-024 | Protocol changes after implementation break vectors/resume | 3 | 4 | 12 | protocol freeze before release, versioning, ADR, migration policy |
| R-025 | AI-generated implementation diverges from specification | 4 | 4 | 16 | goal-specific prompts, tests first, review checklist, no giant PRs |

## 3. Stop-ship risks

Any of the following blocks public release:

- incorrect file can be committed as successful;
- nonce/key reuse is possible;
- SAS is not transcript-bound;
- path traversal reaches outside destination;
- malformed frame can reliably crash the process;
- unexpected network connection occurs in default offline build;
- required dependency license is unknown;
- camera remains locked after normal app exit on primary certified hardware;
- transfer cannot recover after ordinary frame loss;
- logs contain file content or keys.

## 4. Decision thresholds

### Camera backend replacement

Replace or add fallback if:

- more than 20% of tested physical cameras fail basic open/capture/release;
- a primary target device has an unresolved blocking bug;
- backend update cadence/security becomes unacceptable.

### Standard QR product viability

Before investing in full polish, Goal 2/3 must demonstrate:

- stable duplex decode;
- useful measured throughput for target use;
- recovery from obstruction;
- manageable CPU and window layout.

If throughput is too low, do not discard the architecture. Keep OTX/session/security and evaluate multi-QR or specialized codec earlier through a controlled ADR.

### RaptorQ disable decision

Keep direct selective-repeat as fallback. Disable RaptorQ by default if its measured overhead, memory, or implementation risk outweighs loss recovery at actual QR rates.

## 5. Risk review cadence

- update after every implementation goal;
- review before dependency major upgrades;
- review after each new certified camera pair;
- resolve or accept all high residual risks before release candidate;
- record evidence links in project issue tracker.

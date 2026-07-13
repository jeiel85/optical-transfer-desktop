# 12. Performance and Tuning

## 1. Measurement principle

Optimize verified logical throughput, not QR display rate. A high frame rate that creates decode loss, retransmission, or decoder backlog is slower in practice.

```text
verified_throughput = newly verified original file bytes / elapsed time
```

Track transformed bytes separately so compression does not make reporting misleading.

## 2. Performance budget

Baseline target on a common Windows laptop:

| Subsystem | Budget |
|---|---:|
| Camera capture | sustained configured FPS, no growing queue |
| Preprocess | < 8 ms median for active ROI |
| QR decode | p95 less than 65% of symbol hold time |
| Protocol parse/auth | < 1 ms typical frame |
| QR encode | complete before next display deadline |
| UI state processing | < 16 ms per update, preferably much lower |
| Disk write | keep up with verified optical throughput |
| Working memory | ≤ 350 MiB for 1 GiB transfer target |

Budgets are measured rather than assumed.

## 3. Default transport parameters

Starting values after coarse calibration:

| Parameter | Default |
|---|---:|
| QR target rate | 5 fps |
| Total OTX frame bytes | profile-specific, target 512 |
| Plain symbol payload | conservative default 384 bytes; negotiated profiles may use 768–1024 bytes after self-test |
| QR error correction | profile-defined, compatibility-biased |
| Capture queue | 2 frames |
| Decode workers | 2 |
| Preview rate | 5 fps |
| File block size | 256 KiB |
| Active receive blocks | 4 per stream |
| RaptorQ initial repair overhead | 3% or measured policy |
| ACK interval | 250–500 ms, adaptive |
| Journal checkpoint | each verified block or bounded time interval |

These are starting points, not universal optimums.

## 4. Theoretical useful-rate estimate

For planning only:

```text
useful_rate ≈ target_fps
              × plaintext_symbol_bytes
              × unique_decode_ratio
              × (1 - protocol_control_fraction)
              × (1 - FEC_overhead_fraction)
```

Example using non-guaranteed illustrative values:

```text
8 fps × 384 bytes × 0.95 × 0.88 × 0.97
≈ 2,491 bytes/s
≈ 2.43 KiB/s
```

This simple estimate shows why standard QR performance depends heavily on payload density and frame rate, and why measured targets must be realistic. Higher practical rates require larger symbols per QR, faster frame changes, multiple QR tiles, or a specialized codec. The release throughput targets must be confirmed on hardware; they are not derived solely from this formula.

## 5. Multi-symbol option

A future standard-QR optimization may display two or four independent QR symbols per screen frame. It is not enabled initially because:

- each symbol occupies fewer camera pixels;
- decoder cost and ambiguity increase;
- laptop cameras may not resolve dense modules;
- reverse control also needs space;
- alignment is harder.

The codec abstraction may expose `max_symbols_per_image`. Any multi-symbol mode needs separate calibration and capability negotiation.

## 6. Camera optimization order

1. select a reliable camera format;
2. crop to tracked ROI;
3. extract luminance without RGB conversion;
4. drop stale frames;
5. restrict decoder to QR format;
6. avoid repeated allocations using buffer pools;
7. use two workers only if profiling shows benefit;
8. apply contrast/rectification only on failures;
9. reduce preview rate under pressure;
10. add platform-native capture optimization only after evidence.

## 7. QR encode optimization

- preallocate frame and rendered-image buffers;
- cache static handshake/calibration symbols when payload repeats;
- render next frame asynchronously;
- repeat current symbol if next is late;
- keep writer configuration objects reusable;
- benchmark bundled ZXing writer versus a pure Rust writer only if encode becomes material;
- never reduce quiet zone or use non-integer scaling for speed.

## 8. Protocol scheduling optimization

### Control fraction

ACKs should be frequent enough to stop unnecessary repair frames but not consume most reverse-channel capacity. Coalesce ACK state and send immediately when:

- a block completes;
- disk/storage status changes;
- profile downgrade requested;
- cancellation or error occurs.

Otherwise send at the adaptive interval.

### Bulk frame selection

For each stream:

1. send unsent systematic symbols;
2. send requested repair symbols for the least-progressed active block;
3. avoid repeatedly sending the same systematic symbol unless direct mode requests it;
4. stop a block immediately after receiver reports recovery;
5. keep a small repair cushion only if ACK RTT is long.

## 9. RaptorQ tuning

Parameters:

- `block_size`: larger reduces manifest/decoder overhead but increases recovery latency and memory;
- `symbol_size`: bounded by QR payload;
- initial repair count: based on recent erasure rate;
- active blocks: bounds memory;
- systematic-first behavior: enables decode-free direct completion when no loss.

Recommended search space:

```text
block_size ∈ {64 KiB, 128 KiB, 256 KiB, 512 KiB}
active_blocks ∈ {2, 4, 8}
initial_repair_overhead ∈ {0%, 2%, 5%, 10%}
```

Choose by benchmark and loss profile. Do not expose arbitrary dangerous values from peer input.

## 10. Compression tuning

Compression can reduce optical bytes dramatically for text but wastes CPU for already compressed media.

Decision process:

1. sample up to 4 MiB across beginning/middle/end;
2. compress sample at low/medium zstd level;
3. estimate ratio;
4. enable only if estimated savings ≥ 5%;
5. use streaming level selected to remain much faster than optical output;
6. permit user to disable.

Since optical throughput is comparatively low, moderate compression CPU is usually acceptable, but pre-pass latency must be visible for very large files.

## 11. Memory budget model

Approximate receive memory:

```text
camera buffers
+ preprocess buffers
+ decode buffers
+ rendered QR buffers
+ active RaptorQ block decoders
+ storage queue
+ UI/WebView
+ logs/runtime overhead
```

Core transfer memory must be bounded independently of file size. If one RaptorQ decoder requires too much memory at selected block size, reduce active blocks or block size.

## 12. Adaptive controller observability

Record each controller decision:

```json
{
  "decision": "decrease_fps",
  "from": 10,
  "to": 7,
  "success_permille": 640,
  "p95_decode_us": 112000,
  "hold_ms": 100,
  "queue_p95": 2,
  "profile": 3
}
```

No filenames or payload content.

## 13. Performance regression thresholds

On controlled fixture images and dedicated benchmark runners:

- protocol/crypto regression > 20% requires review;
- QR decode regression > 15% requires review;
- memory regression > 20% in large-file test requires review;
- verified hardware throughput regression > 15% on two consecutive runs requires investigation;
- no performance optimization may relax correctness or authentication tests.

## 14. High-speed mode criteria

A specialized codec integration is justified only if:

- median verified throughput improves by at least 3× on the primary hardware pair;
- success remains stable under angle/lighting tests;
- CPU does not cause UI or camera starvation;
- packaging and license obligations are manageable;
- it remains optional and negotiated;
- standard QR compatibility mode remains fully supported.

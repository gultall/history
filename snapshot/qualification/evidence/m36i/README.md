# M36i installed qualification

The qualification ran in disposable installed QEMU guests with KVM, four vCPUs and the enrolled Alice fixture. The desktop was 800 × 600 for both display backends. The production image rendered the expected version before sign-in. [Splash](version.png) · [Saved Paint document](paint-saved.png) · [Recovered Paint document](paint-recovered.png)

| Installed check | Observed result |
| --- | --- |
| Paint | Programs and search launched Paint. Colored strokes, erase and Undo, both outlines, text Undo and replacement, Save, Save As and denied-destination recovery passed. Exact saved PNG pixels and both native Image Viewer openings passed. |
| Ordinary fallback | The compositor explicitly denied bulk admission. Paint recorded ordinary copied transport and repeated the drawing and PNG workflow. |
| Explicit rejection | A malformed patch received a matching rejection. The compositor retained the published image and pending damage. The retained damage reached the display. The same-title probe emitted an empty batch with zero submissions. |
| Lost publication reply | The stroke reached output on the first connection. The watchdog classified the outcome as uncertain with `-110`. The replacement reproduced the canvas pixel for pixel. One Undo restored the pre-stroke canvas. The separate close case followed the pending close confirmation. |
| Output interruption | Generation 1 completed one of two regions before the second returned `-11`. No success record exists for that batch. A further edit committed after reacquisition and before snapshotting. Generation 2 completed a one-region full repaint with both edits. The full-output reference and independent expected Paint pixels matched. |
| Screenshot regression | Programs, search, Print Screen, distinct home PNGs and overlapping-window pixels passed. Alice and Owner both reopened the results in the bundled Image Viewer. |

## Paint latency and background animation

The workload injected 160 motion reports per backend. Both runs delivered and matched all 160 cumulative edits. The latency starts at the seat report and ends at the first successful batch containing that edit or a later image with its effect. Percentiles use nearest rank.

| Display completion source | Delivered | Matched | Distinct frames | p50 | p95 | First motion |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Virtio fenced transfer and flush | 160 | 160 | 30 | 14.80 ms | 35.84 ms | 21.02 ms |
| GOP framebuffer writes | 160 | 160 | 50 | 9.07 ms | 21.51 ms | 18.48 ms |

The virtio run superseded 130 accepted Paint uploads before successful output, and GOP superseded 110. Both measured Paint intervals had zero empty or interrupted batches. The separate fault runs exercised those outcomes. Scopa had 45 and 69 distinct sampled revisions on virtio and GOP respectively. On both backends the foreground Terminal changed its visible shell output while the Scopa animation was still visible and saved the exact expected bytes. [Virtio timing](timing-virtio.json) · [GOP timing](timing-gop.json) · [Concurrent foreground input](scopa-terminal.png) · [Fault records](fault-records.txt)

The designated ThinkPad run remains unverified. The elapsed times here use guest software completion for each named backend.

The installed driver and replay commands are documented in the implementation record. [Qualification commands](../../../docs/M36i-IMPLEMENTATION.md#qualification)

| Local image under `build/` | SHA-256 before enrollment |
| --- | --- |
| `ponderosa-system.img` | `ff5c9f638867b1ed83aebab7ae56266e8e8844056ac0ae577ba90cc192f36647` |
| `ponderosa-m36i-timing.img` | `0e28aa08cfb8f8d0707c2e82ef2e7c914f7c2e6c4d6f1e8fc6d9ba1035d39340` |
| `ponderosa-m36i-reject.img` | `dcf1f21d5a38d3a10403638b46089b16f86a11d606989daa8359186d11dab670` |
| `ponderosa-m36i-lost-v2.img` | `11f6445da24c6fb11f35cca7b9008931d1306ceebecc8c5501bb016b1ec4b35b` |
| `ponderosa-m36i-interrupt.img` | `44fabfa4f57ae44dbdd07f56ce9897ad7116cd65993b967560981544f4e2db5d` |
| `ponderosa-m36i-copied-v2.img` | `5583f9fb1f522ee5793f6a761a4e1a3144e92a8e70e59fc52966f87edc97736f` |

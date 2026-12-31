# M36i graphics spikes

**Owner decision following the spikes.** M36i delivers Paint, pacing and bulk IPC. M36j delivers shared surface buffers. The measurements below are KVM engineering evidence; physical qualification remains open. [Adopted design and delivery split](../../../docs/GRAPHICS-SURFACES.md)

**Original spike recommendation.** Pursue a small pacing change for the compositor and animated clients. Keep Paint on bulk IPC with tight stroke damage. Shared staging has a clear payoff for frequent large replacements, but the measured brush and typical Scopa frame gain little from it. Reopen the shared-buffer decision if the real Paint workload frequently submits large patches and acknowledged bulk copies consume its frame budget. Qualify the real application on the designated ThinkPad before treating the KVM rates as a hardware target.

## What was measured

The pacing image is based on M36c commit `48d11008`. It uses the managed Scopa window, production card rasterizer, previous-frame damage detection, bulk upload, compositor and graphics lease. A deterministic computer play repeats the first 18 poses of the same moving card. Holding the poses fixed makes the amount of drawing comparable when one policy wakes more often. This experiment measures steady motion. The separate eight-turn replay includes real deal transitions, menus, captures and animation pauses.

The VMs use four KVM vCPUs and 1 GiB RAM. Paired backend comparisons use an 800 × 600 desktop, with an additional 1920 × 1080 firmware run for rapid brush input. The firmware profile removes the virtio GPU and uses the GOP framebuffer, with normal input sent through QEMU. The equivalence to the ThinkPad is the software path and lease contract. Panel refresh, pixel response, memory bandwidth at the physical mode, thermals and built-in pointer timing require the machine.

A display timestamp marks successful return from the final damaged-region present. Virtio reports fenced completion. GOP reports completion of the CPU framebuffer writes. Neither backend supplies a panel scanout timestamp. For the brush, the starting timestamp is the guest input report for the delivered motion. The visible result was separately checked in a screenshot. Milliseconds below use the median and nearest-rank 95th percentile.

## Frame pacing

The current client schedules the next wake 16.67 ms from the actual start of its latest animation iteration. The compositor independently limits consecutive repaint starts relative to its actual start. In the client spike each target advances from the previous target, skipping elapsed slots. In the compositor spike continuous work keeps the previous deadline's phase and rebases after a long gap. Each backend ran 180 poses per pass in client A/B/B/A order, first with existing compositor pacing and then with the compositor change. The first 18 poses of each pass are warmup. Each row pools two passes, with 324 attempted poses. Rates use actual displayed intervals within passes. Each gap is measured from one completed presentation to the next, including the time spent waiting for new content.

| Changed deadlines | Virtio frames/s | Virtio gap p50 / p95, ms | Virtio poses shown | GOP frames/s | GOP gap p50 / p95, ms | GOP poses shown |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Existing | 50.5 | 19.97 / 21.37 | 324 | 49.9 | 20.07 / 20.95 | 324 |
| Client only | 51.1 | 19.96 / 20.88 | 276 | 50.1 | 20.05 / 20.59 | 270 |
| Compositor only | 50.5 | 19.94 / 21.50 | 324 | 49.9 | 20.06 / 21.50 | 324 |
| Both | 60.0 | 17.20 / 20.42 | 324 | 60.0 | 16.70 / 18.86 | 324 |

Both deadlines together improved throughput by 19–20%. The typical gap improved by 2.8–3.4 ms, with a smaller 1.0–2.1 ms improvement at p95. Neither backend consistently meets every 16.67 ms interval. The compositor-only change moved a ready commit into the renderer sooner, while the client continued supplying around 50 distinct poses/s. The client-only change increased work the compositor coalesced.

| Scopa stage, ms (p50 / p95) | Virtio existing | Virtio both | GOP existing | GOP both |
| --- | ---: | ---: | ---: | ---: |
| Deadline to client wake | 3.40 / 3.86 | 1.91 / 5.98 | 3.41 / 3.68 | 1.58 / 3.79 |
| Scopa rasterization | 0.50 / 0.73 | 0.48 / 0.67 | 0.35 / 0.63 | 0.44 / 0.69 |
| End of raster to client acknowledgment, including diff and upload | 1.30 / 2.28 | 1.31 / 2.22 | 1.18 / 2.06 | 1.16 / 2.00 |
| Commit to start of matched repaint | 2.39 / 19.35 | 1.59 / 7.62 | 3.50 / 9.09 | 1.50 / 4.75 |
| Repaint start through software composition | 0.08 / 0.16 | 0.07 / 0.14 | 0.06 / 0.13 | 0.06 / 0.11 |
| End of composition through region presentation | 0.58 / 0.89 | 0.53 / 0.88 | 0.16 / 0.29 | 0.16 / 0.28 |
| Scheduled pose deadline through present completion | 8.00 / 25.11 | 6.85 / 10.23 | 10.07 / 14.04 | 5.06 / 7.34 |

Both sides share the guest monotonic clock. The renderer captures the latest board commit under the scene lock. Analysis matches that stamp to the client's request interval and counts the first completed frame with that stamp. The software composition interval includes snapshot preparation. The present interval includes pin release and all damaged-region submissions. Stage quantiles come from different observations and are reported individually. Client and renderer buffer timestamps in memory and export them after the last timed brush input. Earlier attempts that emitted per-frame diagnostic text between passes hit the client watchdog and were excluded. [Client samples](client.csv.gz) · [Renderer samples](renderer.csv.gz)

## Pointer-driven brush

The Paint proxy keeps a 608 × 420 managed surface and stamps overlapping 12 × 12 color patches along a held-button path. Each accepted dab uses the normal single-request bulk path and clones the private server snapshot. The host sends relative motions, while timing begins at the corresponding guest input report. A mid-stroke capture verifies both brush colors. The actual M36i Paint application and full-canvas edit/undo workloads remain to be qualified.

With the existing compositor and nominal 22 ms between host motions, both backends displayed all 100 measured dabs. Input to present completion was **12.58 / 21.15 ms on virtio** and **11.87 / 20.77 ms on GOP**. The commit-to-repaint wait dominated at 10.98 / 19.12 and 10.49 / 19.27 ms respectively. Client patch round-trip was only 0.75 / 1.54 and 0.92 / 1.47 ms. Completed frame gaps were 20.11 / 40.89 ms and 20.11 / 40.80 ms. A shared staging area would leave most of this input delay in place.

A second held-button test sent host motions roughly 8.3 ms apart, with four 100-dab passes in existing/anchored/anchored/existing compositor order. Brush input stays event-driven in both variants. The latency below covers **all 200 measured motion reports per policy**. It ends at the first display completion whose snapshot includes that dab or a later accumulated canvas revision. A newer dab can already have overpainted part of an older one. The distinct frame count shows how often successive commits coalesced. Frame gaps and rates exclude pauses between passes.

| KVM backend | Compositor | Distinct frames / 200 dabs | Frames/s | Frame gap p50 / p95, ms | Input to ink progress p50 / p95, ms |
| --- | --- | ---: | ---: | ---: | ---: |
| Virtio 800 × 600 | Existing | 91 | 49.8 | 20.05 / 20.90 | 11.27 / 20.14 |
| Virtio 800 × 600 | Anchored | 110 | 59.8 | 18.23 / 20.63 | 10.21 / 19.96 |
| GOP 800 × 600 | Existing | 94 | 50.8 | 20.05 / 20.45 | 11.27 / 20.21 |
| GOP 800 × 600 | Anchored | 110 | 60.1 | 16.01 / 20.26 | 9.88 / 17.46 |
| GOP 1920 × 1080 | Existing | 98 | 50.1 | 20.08 / 20.82 | 11.57 / 20.63 |
| GOP 1920 × 1080 | Anchored | 110 | 60.0 | 16.47 / 20.15 | 9.67 / 16.99 |

At the project's 1080p firmware setting, anchoring the compositor improved median ink latency by 1.90 ms and p95 by 3.64 ms. Virtio's p95 gain was only 0.18 ms. The portable result was more frequent visible progress on all three configurations. The window and edited region stayed the same size at 1080p. Enlarging the canvas or invalidating the whole physical display is a separate workload. [1080p brush capture](gop-1080-brush.png) · [Fast brush client samples](client-fast.csv.gz) · [Fast brush renderer samples](renderer-fast.csv.gz)

## Scopa transport replay

Two complete eight-turn runs per transport used the same saved fixture, seed, driver and virtio GPU. All four played the same line with three captures. Bulk opcodes 23/24 and shared opcodes 25/26 confirmed the selected transport. The numbers are inter-commit gaps from the guest monotonic clock. The existing replay convention filters gaps above 150 ms to remove interaction pauses. This removed one gap per run. The raw file retains every board commit.

| Transport and run | Gaps | All p50 / p95, ms | Fitting patches p50 / p95, ms | Larger uploads p50 / p95, ms |
| --- | ---: | ---: | ---: | ---: |
| Bulk 1 | 610 | 20.08 / 53.58 | 20.04 / 21.56 | 23.39 / 71.87 |
| Shared 1 | 607 | 20.06 / 50.72 | 20.03 / 21.58 | 20.65 / 92.92 |
| Shared 2 | 616 | 19.97 / 48.08 | 19.96 / 21.47 | 20.22 / 92.53 |
| Bulk 2 | 618 | 20.02 / 53.75 | 19.99 / 21.60 | 23.13 / 93.92 |

The fitting threshold is 65,504 bytes. Shared staging saved about 2.5–3 ms at the large-upload median. Overall p95 improved by about 3–6 ms across the observed runs. Large-upload p95 had only 46–47 observations per run and showed no repeatable improvement. This is the earlier benchmark implementation of bulk IPC, which allocated its upload packet per call. The shipping M36b client reuses its packet. The separate fixed-size test accounts for that difference. [Raw Scopa commits](scopa-replay.csv.gz)

## Fixed-size transport costs

The test alternated bulk, shared, shared, bulk in one guest on each backend. Both paths used the same source pixels, live window, acknowledged commit, and private compositor snapshot. Bulk kept one reusable 64 KiB packet as the shipping client does. Shared staging copied rows into the mapped arena and sent a control request. Pixel generation precedes the timer. Packing, transport, server work and acknowledgment are included. The test exercised 32 iterations per pass across all four sizes, discarding the first two of each pass. Each cell contains 60 timed requests across two passes.

| Upload | Pixel bytes | Virtio bulk p50 / p95, ms | Virtio shared | GOP bulk | GOP shared |
| --- | ---: | ---: | ---: | ---: | ---: |
| 12 × 12 brush dab | 576 | 0.42 / 0.77 | 0.41 / 0.82 | 0.41 / 0.55 | 0.41 / 0.50 |
| 96 × 64 patch | 24,576 | 0.53 / 0.82 | 0.42 / 0.62 | 0.51 / 0.72 | 0.42 / 0.55 |
| 200 × 120 patch | 96,000 | 1.23 / 1.55 | 0.43 / 0.60 | 1.13 / 1.81 | 0.44 / 0.68 |
| Full 608 × 420 upload | 1,021,440 | 5.72 / 6.60 | 0.60 / 0.86 | 5.68 / 7.24 | 0.64 / 0.93 |

Shared staging saved 0–0.01 ms at the brush median, about 0.1 ms at 24 KiB, 0.69–0.80 ms at 96,000 bytes and about 5.0–5.1 ms for a full frame. The full upload creates a new image and avoids the prior-image clone that a patch incurs. In the separate current-bulk brush workload, funding the private snapshot took 0.31 / 0.86 ms on virtio and 0.40 / 0.82 ms on GOP. Copying the previous image took 0.06 / 0.21 and 0.07 / 0.13 ms respectively. This explains why optimizing the small message alone has little effect. [Raw upload samples](uploads.csv.gz)

## Production tradeoffs

The ranges below are rough planning estimates for one engineer familiar with the graphics and VM code. They cover implementation and focused qualification. Hardware availability and the rest of Paint are separate.

| Option | Estimated engineering complexity | Portability, cost and failure behavior |
| --- | --- | --- |
| Keep bulk IPC and report tight stroke damage | Low, about 1–2 days to integrate and verify damage reporting. Paint already knows the brush bounds. | A 12 × 12 dab transfers 576 bytes in one request. Connect can fall back to ordinary copied packets on rejection or allocation failure. On both backends the compositor owns the immutable published image. |
| Anchor animation and compositor deadlines | Low to moderate, about 2–5 days. Local monotonic arithmetic, with explicit idle, missed-deadline, slow-present and display-reacquisition cases. | Skip elapsed slots and coalesce pending work. Rearm immediately after idle. Global compositor changes also affect cursor, typing and other windows. Preserve wake-on-damage, and avoid polling or busy-waiting on the laptop. |
| Reuse compositor snapshot storage | Moderate, about 1–2 weeks. Requires tracking what changed since each spare was last current, handling pinned readers, resize, and backing allocation failure. | Addresses a full-window allocation and clone that even a tiny patch currently pays. The measured allocation and copy time bounds the direct saving. A spare costs about 1 MiB at 608 × 420. Reuse only an exclusively owned spare, and publish atomically after all rows validate. |
| Share a client staging buffer, then copy into a private snapshot | High, about 2–4 weeks. Requires a window-scoped memory capability, mapping and lifetime accounting, and a commit protocol. | Reduces large upload traffic on either backend. It retains the snapshot clone, composition and final present. Bind handle rights to the connection and authorized recipient, bound geometry and offsets, initialize pages, and use per-generation ownership. Recycle a slot only after acknowledgment. Release mappings and pins on close, process death, resize, cancelled admission and failed submission. Retain copied bulk and ordinary fallback. |
| Publish shared buffers directly | Highest, several additional weeks beyond staging, with greater uncertainty. Requires an enforceable immutable handoff and renderer release notification, plus more buffers or producer backpressure. | Could remove the private snapshot clone as well as the upload. A client-writable published image can change while being composed. A cooperative sequence number alone cannot preserve immutability. Revoke writable aliases or transfer ownership before publication, pin until the final reader releases it, and preserve the preceding image on failure. Any further gain over shared staging is unmeasured. |

The older shared-staging prototype uses one fixed 1 MiB arena for a byte-identified benchmark client and compositor. Its synchronous reply prevents reuse by that client while copying. A production implementation would need the authorization and teardown contract above. Both designs still validate the display lease and submit damage through the selected backend.

A 608 × 420 window has 1,021,440 bytes of pixels. At 1920 × 1080, one whole-canvas clone is 8,294,400 bytes. At 3840 × 2400 it is 36,864,000 bytes. At 60 partial commits per second those last two sizes would copy 498 MB/s and 2.21 GB/s of logical payload before composition, even for a 576-byte brush update. Elapsed time depends on the machine and active canvas size. The physical record includes a 3840 × 2400 framebuffer and a later 1920 × 1080 firmware request. [ThinkPad mode record](../../../docs/M14-HARDWARE-TEST.md)

For shared staging, fixed client-write and compositor-read mappings suffice if the compositor validates copied metadata separately, treats pixel bytes as untrusted and publishes a private immutable result. An uncooperative producer can corrupt its own picture during the copy. It must have no access to another window, stale generation or renderer-owned storage. A direct-publish contract with enforceable immutability has more stringent VM requirements. [M16 shared graphics dependency](../../../milestones/16/16.md)

## Reproduction and qualification

Run `python3 qualification/evidence/m36i-spikes/summarize.py` to compute the tables from the archived CSVs. Pacing statistics come from two passes per policy within a boot. The real Scopa transport replay ran twice per transport. These ranges describe those runs. The experiments did not measure battery draw, physical refresh, or whole-hand Scopa input-to-panel latency.

For a fresh pacing run, export commit `48d11008f5b572102c632e59bd2b397ce09c418f` to a temporary source directory outside the repository. Apply one of the two gzip-compressed unified diffs there using `gzip -dc PATCH | git apply -`. Build with `python3 tools/ponderosa.py build --system --system-image /absolute/path/to/spike.img`. The diagnostic Scopa launches its workload immediately. The driver takes the image, an M30a-enrolled Alice fixture, and a fresh output directory. Add `--firmware` for GOP. The fast-brush image also takes `--fast-brush`, and `--firmware-size 1920x1080` repeats the high-resolution test. The Scopa pose and brush timestamps are in the guest serial transcript. [Pacing patch](timing-probe.patch.gz) · [Fast-brush patch](fast-brush-probe.patch.gz) · [KVM driver](run_timing.py)

The local fixed-size diagnostic can be replayed with the same driver and `--sizes`, optionally adding `--firmware`. Its temporary guest-lifetime shared arena is benchmark-only. The measured disk images are recorded here so future comparisons can identify the exact binaries.

| Diagnostic | Local image under `build/m36i-spikes/` | SHA-256 before fixture enrollment |
| --- | --- | --- |
| M36c Scopa pacing and 22 ms brush | `probe4.img` | `8a21524142c8234f40d5e0844b427f83fc1057116a47e02d9cd2075acf2592e8` |
| M36c fast brush | `brush.img` | `be13b35b5f4b8b09c72efc865171f3314c5bbbb41a7ce80f168a353f702a6b54` |
| Fixed-size prototype, reusable bulk packet | `sizes-fixed.img` | `dc39b15de3eca9babafa78377710f4fc173d00a5441c007a617a0e1debf2dc18` |

For ThinkPad qualification, repeat the native Scopa animation and actual Paint strokes at the recorded boot mode using the built-in pointer. Include an idle-to-first-stroke check, slow and rapid drags, a large canvas, and full-image undo. Compare guest input-to-GOP completion with the KVM distributions. Measuring physical input-to-light latency requires observing the panel separately. Keep the compositor's immediate wake after idle, its slow-display backpressure, and both copied transports as acceptance checks.

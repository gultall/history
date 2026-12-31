# M36i corrective qualification

The guest builds use the corrected source at `1f05f82176923e0f1337d9b52d6b023e4d482f15` on `milestone_36i_dev`. The accepted base is `1a5f1ef8c366e9f8350c7e38d65611e64a49923a`. The independent reviewer tested `c94ca3ae3c36eb8d1c10da37b452e71002b17c7b` and recorded R36I-01 in `fcfdf56c`. The earlier results remain historical evidence for their own images. [Independent review](../../../../MILESTONE_REVIEW.md) · [Original evidence](../README.md)

## R36I-01

The presentation loop propagated a scratch allocation failure out of the application continuation, which owned the unsaved document and Undo. The first publication on a replacement had the same lifetime problem. Paint now releases obsolete scratch storage before allocating for a different extent. On a presentation ENOMEM it retains the document, Undo, repaint request and current connection. The existing event wait and keepalives continue, with retries at least one second apart for the failed size. A different configure can try immediately. The compositor retains any acknowledged image. A replacement window has no image until its first successful publication. The transport and syscall contracts remain applicable. [Implementation and fault setup](../../../../docs/M36i-IMPLEMENTATION.md#copied-presentation)

The resize driver failed at `resize-refused-image-retained` on the reviewer's diagnostic build of the defective revision. Its probe refuses replacement scratch allocation after the initial allocation has succeeded. The launch and both strokes passed, then the window disappeared on maximize.

The corrected resize driver held the refusal across the five-second idle lease and observed six spaced refusals on one connection. After restoring the window, it checked the visible canvas against an independently rasterized reference. It saved both the restored document and the result of one whole-stroke Undo. Both 662 × 390 PNGs matched every expected RGB pixel, including white growth margins. [Saved after restore](m36i-resize-restored.png) · [Saved after Undo](m36i-resize-undone.png)

The corrected lost-reply cases each refused two scratch allocations before the replacement's first full publication. The first connection displayed the edit before timing out. The replacement matched those pixels, one Undo matched the pre-edit canvas, and the separate close case honored the pending discard decision. These checks use injected ENOMEM at the presentation allocation boundary. Actual whole-system memory exhaustion and physical hardware were outside these runs.

## Validation

`just --tempdir /tmp fmt test-paint test-window-policy test-card-games test-image-decoder` passed formatting, 115 Rust tests and five decoder tests. Paint passed the configured native Clippy flags, including `-D warnings` and `-D clippy::undocumented_unsafe_blocks`. The production build and six diagnostic builds passed packaging and filesystem checks.

The production and forced ordinary copied guests passed the full Paint drawing, resize and PNG workflow, including Image Viewer reopening. The malformed patch received a matching negative reply, retained the image and damage, and produced a separately identified empty batch with zero submissions. The interrupted output stopped at the second region after one successful submission. The old batch had no completion. A concurrent edit reached the scene before the next generation's full repaint, whose pixels matched the independent reference. The Screenshot guest passed distinct rapid captures, overlapping-window pixels and reopening in Image Viewer under both accounts. [Fault records](fault-records.txt) · [Image and fixture SHA-256](fingerprints.txt)

Each timing run injected 160 motion reports. The virtio guest recorded 159 delivered edit motions and the GOP guest recorded 160. Every delivered edit matched a successful output batch that included its effect. Both captured the final cumulative stroke, observed Scopa animation while the foreground Terminal accepted input, and verified the exact shell-written bytes.

| Software completion source | Delivered / matched | Distinct completed frames | p50 | p95 | Empty / interrupted during stroke | Distinct Scopa revisions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Virtio fenced transfer and flush | 159 / 159 | 30 | 14.52 ms | 34.21 ms | 0 / 0 | 61 |
| GOP framebuffer writes | 160 / 160 | 54 | 8.56 ms | 19.23 ms | 0 / 0 | 65 |

The latency interval begins at the seat report and ends at software output completion. [Virtio timing](timing-virtio.json) · [GOP timing](timing-gop.json)

## Reproduction

All guest runs used Linux QEMU 11.1.3 with KVM, four vCPUs and disposable installed disks derived from `build/m36b-verified-windows/boot.img`. The production `/etc/version.jsonc` matched `config/version.jsonc` byte for byte. The installed drivers verified the rendered **Milestone 36i** splash before sign-in.

Build each image with `python3 tools/ponderosa.py build --system --system-image IMAGE`. Set `PONDEROSA_M36I_TRACE=1` for each diagnostic image. Leave all diagnostic options unset for production. Run `python3 tools/qualify_m36i.py IMAGE FIXTURE OUT --accel kvm` with the options below and a separate output directory for each case.

| Image | Additional build environment | Driver options |
| --- | --- | --- |
| `production.img` | None | Default Paint workflow |
| `resize.img` | `PONDEROSA_M36I_PAINT_ALLOC=resize` | `--case resize-alloc` |
| `recovery.img` | `PONDEROSA_M36I_FAULT=lost PONDEROSA_M36I_PAINT_ALLOC=recovery` | `--case lost --expect-recovery-refusal` and `--case lost-close --expect-recovery-refusal` |
| `copied.img` | `PONDEROSA_M36I_FAULT=copied` | `--expect-copied` |
| `reject.img` | `PONDEROSA_M36I_FAULT=reject` | `--case reject` |
| `interrupt.img` | `PONDEROSA_M36I_FAULT=interrupt PONDEROSA_M19D_VERIFY_DAMAGE=1` | `--case interrupt` |
| `timing.img` | Trace only | `--case timing` on virtio and `--case timing --firmware` on GOP |

Run the Screenshot regression with `python3 tools/qualify_m36h.py PRODUCTION FIXTURE OUT --accel kvm --bundled-viewer --version-label 'Milestone 36i'`.

The ThinkPad P16 Gen 2 was unavailable. The founder-authorized combined physical gate remains open under QUAL-012 before M36j acceptance. [QUAL-012](../../../debt/QUAL-012.md)

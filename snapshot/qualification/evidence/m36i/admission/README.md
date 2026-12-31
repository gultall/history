# M36i replacement admission qualification

The corrected guest source is `206d25d89b6efe2db450e865e175875ef8c6faf6` on `milestone_36i_dev`, based on accepted master `1a5f1ef8c366e9f8350c7e38d65611e64a49923a`. The independent reviewer tested `b25baef6d57102ff5cc509b386dd527a1e88fd7a` and recorded R36I-02 in `2c2b1a56`. R36I-01 was resolved in that review. The original runs and the first correction's results remain evidence for their own revisions. [Independent review](../../../../MILESTONE_REVIEW.md) · [R36I-01 evidence](../corrective/README.md)

## R36I-02

When both replacement admissions failed, Paint propagated the ordinary CONNECT error out of the continuation that owned the canvas, Undo and close decision. Paint now retries a replacement CONNECT after one second on ENOMEM. The failed connector has already retired its watchdog attempt and released its local endpoints and mappings. The compositor's existing admission rollback releases its slot and returns the explicit error. The fresh connection starts with a full image from the same document. Initial launch still returns its error immediately. Other connection errors retain their existing handling. [Presentation and recovery contract](../../../../docs/M36i-IMPLEMENTATION.md#copied-presentation)

The corrected guest combined both compositor updates-endpoint refusals with the two replacement scratch-allocation refusals from R36I-01. Each case observed the published blue mark before reply timeout, bulk and ordinary ENOMEM, and readmission 1.019 seconds later for Undo and 1.030 seconds later for close. After the scratch refusals, the full publication restored the visible 512 × 288 canvas exactly. One Undo removed the blue mark and restored the entire pre-edit viewport. The separate close case reached the replacement with the same pixels and closed after the pending discard confirmation. [Before the blue mark](before-lost-reply.png) · [Published on the original connection](published-before-reply.png) · [Recovered on the replacement](recovered-image.png) · [After one Undo](recovery-undo.png)

The negative control used `/bin/paint` built from `2c2b1a56` with tracing. A standalone archive build reset during early boot on two attempts. To isolate the tested change, I installed the pre-fix executable in a copy of the corrected `admission.img`, preserved its inode mode, owner, group and ACL, verified the installed executable bytes, and ran a read-only ext4 check on the repackaged root. This guest displayed the blue mark and logged both admission refusals. The driver then timed out waiting 35 seconds for the second window publication. The injected fault had stopped refusing admission, and the unchanged compositor produced no new admission attempt from the pre-fix Paint process. [Admission and publication records](admission-records.txt)

## Validation

`just fmt test-paint test-window-policy test-card-games test-image-decoder` passed formatting, 115 Rust tests and five decoder tests. Paint and compositor passed the configured native Clippy flags with the admission fault enabled. The compositor also passed the `m17_test` lint invocation. Both Python drivers passed `py_compile`. One production build and six diagnostic builds passed packaging and filesystem checks. The installed production `/etc/version.jsonc` matched `config/version.jsonc` byte for byte, and the guest drivers verified the kernel-rendered **Milestone 36i** splash. [Tested images, fixture and SHA-256](fingerprints.txt)

All installed cases used QEMU 11.1.3 on Linux with KVM, four vCPUs and disposable copies of the enrolled data. The production and forced ordinary copied guests passed the drawing, erasure, shapes and text Undo, New, resize, denied Save and retry, PNG Save As and Image Viewer workflow. The resize fault held across the idle lease and restored the same live window. Both newly saved PNGs matched the independent expected pixels and the earlier correction's PNG bytes. The malformed patch retained the image and pending damage, and an empty batch recorded zero submissions. The interrupted output submitted one region successfully and the second returned `-11`. After the concurrent edit, the first refreshed generation completed a full repaint with the expected pixels. [Fault records](regression-records.txt)

Both timing runs verified the cumulative Paint stroke and exact foreground Terminal output while Scopa animated. Each injected 160 motion reports. Latency runs from the seat report to the first successful software output containing that motion's effect.

| Completion source | Delivered / matched | Distinct completed frames | p50 / p95 | Empty / interrupted during stroke | Sampled Scopa revisions |
| --- | ---: | ---: | ---: | ---: | ---: |
| Virtio fenced transfer and flush | 159 / 159 | 28 | 15.91 / 46.98 ms | 0 / 0 | 44 |
| GOP framebuffer writes | 160 / 160 | 53 | 8.83 / 19.88 ms | 0 / 0 | 65 |

[Virtio timing records](timing-virtio.json) · [GOP timing records](timing-gop.json)

The prior Paint, recovery and graphics measurements describe the previous Paint executable. The corrected runs repeat those gates on new images. The earlier Screenshot regression still applies to the same Screenshot implementation and production compositor behavior. The ThinkPad P16 Gen 2 was unavailable. QUAL-012 remains open before M36j acceptance under the founder's combined hardware gate. [Physical qualification](../../../debt/QUAL-012.md)

## Reproduction

Build each image with `python3 tools/ponderosa.py build --system --system-image IMAGE`. Set `PONDEROSA_M36I_TRACE=1` for diagnostic images and leave diagnostic options unset for production. Run `python3 tools/qualify_m36i.py IMAGE build/m36b-verified-windows/boot.img OUT --accel kvm` with the options below and fresh output directories. Set `TMPDIR` to a directory on the workspace filesystem if the host temporary filesystem has insufficient quota.

| Image | Additional build environment | Driver options |
| --- | --- | --- |
| `admission.img` | `PONDEROSA_M36I_FAULT=lost-admission PONDEROSA_M36I_PAINT_ALLOC=recovery` | `--case lost` and `--case lost-close`, each with `--expect-admission-refusal --expect-recovery-refusal` |
| `production.img` | None | Default Paint workflow |
| `resize.img` | `PONDEROSA_M36I_PAINT_ALLOC=resize` | `--case resize-alloc` |
| `copied.img` | `PONDEROSA_M36I_FAULT=copied` | `--expect-copied` |
| `reject.img` | `PONDEROSA_M36I_FAULT=reject` | `--case reject` |
| `interrupt.img` | `PONDEROSA_M36I_FAULT=interrupt PONDEROSA_M19D_VERIFY_DAMAGE=1` | `--case interrupt` |
| `timing.img` | Trace only | `--case timing` on virtio and `--case timing --firmware` on GOP |

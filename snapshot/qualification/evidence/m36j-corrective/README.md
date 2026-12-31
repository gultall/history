# M36j corrective qualification

The local branch is `milestone_36j_dev`. Accepted M36i, the merge base, and
local `master` are `3890eafeedcef20ba48139e18dde200cd791b64b`. The reviewed
implementation is `2b0592e20f731d0734d227f253e16a1d989e339b`. The following
commit, `80006a25`, records the independent review. [Review](../../../MILESTONE_REVIEW.md)

The code and host driver used for the sequential comparison and clean
native run are at `a3b2f71601c5a7be0ca6841b9ee8f1910ebd58ca`.
The native manifest records a clean source tree and a host vCPU overlap
ratio of 1.885. Run `sha256sum -c qualification/evidence/m36j-corrective/SHA256SUMS`
from the repository root to verify the local artifacts. [Fingerprints](SHA256SUMS)

Raw guest logs, captures, images and build manifests are in
`build/m36j-corrective/`. The independent review evidence remains in
`build/review-2b0592/`. Linux host qualification used KVM on the ThinkPad
P16s Gen 4 AMD. The designated physical machine is the ThinkPad P16 Gen 2.

## Findings

| Finding | Correction and coverage |
| --- | --- |
| R36J-01 | Kernel handle lookup formerly confused login control and writable surface kind 17. Login control retains 17, immutable surface read retains 18 and producer uses 19. A common discriminant definition prevents duplicates among the three. The surface dispatcher returns EBADF on payload mismatch. The native C caller supplies real login, producer and sealed grants to wrong-kind operations and requires EBADF. |
| R36J-02 | Boot objects occupy the ordinary 512-byte allocator class. A qualification-only class uses the same reserve, refill and release paths while owning its own slab list. The fixture controls the last-free and allocation-failure preconditions and retains both frame and allocation-accounting assertions. Subsequent full runs exposed stale NOFOLLOW and SENSITIVE flag assertions and four synthetic retirements that skipped executable admission accounting. The ABI probes now exercise both accepted flags and unknown flags. Synthetic sync retirement runs both production accounting steps. |
| R36J-03 | Configured OPEN rejected unsigned preferences larger than the display before geometry could fit them. Clamp to the available client extent before signed chrome arithmetic, then send the actual configure. The window-policy regression covers zero width and height, Paint's 640 × 420 preference on a smaller work area and the largest packed unsigned extent. |
| R36J-04 | The syscall reference and both SDKs describe scope rejection on call 25 and termination during handle reservation on call 56. The native caller exercises producer nondelegability, zero and amplified rights, an unscoped destination, same-scope verified delivery and independent mapping release. Existing register conventions, descriptor sizes and wire layouts continue to apply. |
| R36J-05 | Installed probes hold dirty repaint during malformed shared and negotiated copied submissions, accept a full legacy A → B → A replacement, and exercise two windows, a slow renderer and account replacement. The renderer holds its actual mapping through Paint and scene retirement, verifies the sole reader and backing references, fills 32 surface lengths of private memory, then checks the checksum again after the final normal composition read. The diagnostic records the exact backing frame and charge return. The shutdown probe holds a sealed grant before publication while Alice logs out, observes its retirement, and verifies a blank, usable Paint window in the replacement login. |
| R36J-06 | The comparison profiles buffer native producer and output records for explicit idle export. They report actual transport, both sides' ingest copy bytes and sampled resident mappings. The host driver checks Paint stroke completion, a 1200 × 900 PNG replacement, scrolling, a sparse edit and pixel-exact Undo, move/expose, Editor and foreground Terminal input during Scopa animation. Negative analysis cases reject a fallback presented as direct and prevent post-replacement frames or interrupted batches from satisfying the original cumulative denominator. |

## Qualification and scope

The native suite is `python3 tools/ponderosa.py qualify --single --cpus 4 --ram 512`.
The focused suite is `python3 tools/qualify_m21_vm.py --cpus 4 --ram 512`.
The native checks distinguish remote shootdown, read-only grant use, stale
writer denial and exact accounting after the last kernel pin. The full
qualification includes the renamed progress and filesystem payloads.
The fixture failures and successful runs have separate logs.

The installed direct probe kept the previous scanout current during a
delayed remote acknowledgement. A third CPU left and reactivated the
producer address space while the acknowledgement was held. Seal then
removed the old writer address and the blue edit became visible. The
native remote-writer case independently requires a fault through the stale
address. The installed renderer and logout witnesses each returned 263
identified backing frames and 263 pages of resident charge. The logout
witness completed before account 1000 was admitted.

`just fmt`, `just lint`, `just test-window-policy test-paint test-find-window`
and the Python validator tests succeeded. The Rust tests covered 53
compositor, 19 desktop shell, 10 appearance, 17 Paint and 11 Find cases.
The Python tests covered the existing 26 build/qualification cases and
three comparison regressions. Applying the reviewed timing logic to the
post-replacement negative example incorrectly matched three inputs. The
corrected logic matched two and retained the third as unmatched.

The interrupted-output regression passed on the corrected trace lifetime.
It records one region submitted before the interrupted old-generation
batch, no successful completion for that batch, and a full repaint of
the new generation containing the concurrent edit. [Driver](../../../tools/m36i_graphics.py)

The production Paint workflow ran on virtio KVM and the firmware
framebuffer under KVM. Installed Find passed its three close controls.
The installed splash showed Milestone 36j and the extracted
`/etc/version.jsonc` matched the configured bytes. The inspected `/bin`
contained Paint and Find. A, B, C and surfacedemo were absent.

Reproduce the installed cases with
`python3 tools/qualify_m36i.py IMAGE build/m36b-verified-windows/boot.img OUT --accel kvm --version-label 'Milestone 36j' --case CASE`.
Use a fresh output directory for each execution.

| Case | Image environment |
| --- | --- |
| `reject-configured` | `PONDEROSA_M36J_REJECT_PROBE=1 PONDEROSA_M36I_TRACE=1 PONDEROSA_M36J_SURFACE=staging`. Add `PONDEROSA_M36J_REFUSE_SHARED=1` for the ordinary copied control. |
| `legacy-resize` | `PONDEROSA_M36J_LEGACY_RESIZE=1 PONDEROSA_M36I_TRACE=1`. |
| `renderer-retirement` | `PONDEROSA_M36J_RENDER_PIN=1 PONDEROSA_M36J_SURFACE=direct PONDEROSA_M36I_TRACE=1`. |
| `session-retirement` | `PONDEROSA_M36J_SESSION_PIN=1 PONDEROSA_M36J_SURFACE=direct PONDEROSA_M36I_TRACE=1`. |
| `writer-revocation` | `PONDEROSA_M36J_REVOKE_PROBE=1 PONDEROSA_M36J_SURFACE=direct PONDEROSA_M36I_TRACE=1`. |
| `interrupt` | `PONDEROSA_M36I_FAULT=interrupt PONDEROSA_M36I_TRACE=1`. |
| `comparison` | `PONDEROSA_M36J_COMPARE=1`. Pair each image with `--comparison-path copied`, `staging` or `direct`. Use the corresponding shared selector for staging and direct. |

The stopped native evidence and previous transport timings describe their
original runs. The corrected qualification supersedes the failing native
fixture runs and the asymmetric timing series. The independent review's
lost-reply, abandoned-spare and negotiated resize observations remain
historical evidence for those earlier diagnostic builds.

## Buffered comparison results

The three virtio profiles ran sequentially at 800 × 600. The direct image
also ran on the firmware framebuffer. Completion is measured at the
successful virtio transfer and flush fence or at the return from the GOP
framebuffer write path. The samples are software completion times.

| KVM path | Delivered and matched | Completed Paint frames | p50 / p95 in ms | Idle first motion in ms | Superseded uploads | Idle wakes | Scopa revisions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Virtio copied | 160 / 160 | 42 | 10.80 / 20.16 | 22.88 | 118 | 28 | 67 |
| Virtio staging | 160 / 160 | 40 | 10.49 / 19.39 | 18.72 | 120 | 31 | 68 |
| Virtio direct | 160 / 160 | 43 | 10.41 / 19.53 | 18.32 | 117 | 28 | 64 |
| GOP direct | 160 / 160 | 42 | 10.30 / 19.73 | 20.69 | 118 | 34 | 98 |

Each run injected 160 motion reports and matched all 160 delivered edits.
The timed intervals had zero empty and zero interrupted output batches. Each run
verified foreground Terminal input during Scopa animation. The raw
`timing.json` files retain the frame gaps.

| KVM path | Paint canvas copy bytes | Paint packet copy bytes | Compositor ingest and clone bytes | Maximum Paint scratch or spare bytes | Maximum compositor private bytes |
| --- | ---: | ---: | ---: | ---: | ---: |
| Virtio copied | 17,721,800 | 13,031,880 | 218,395,080 | 1,077,248 | 1,077,248 |
| Virtio staging | 17,721,700 | 0 | 205,363,200 | 1,077,248 | 1,077,248 |
| Virtio direct | 18,914,352 | 0 | 0 | 2,154,496 | 4,096 |
| GOP direct | 18,914,184 | 0 | 0 | 2,154,496 | 4,096 |

Each side retained a 65,536-byte bulk packet mapping. Direct exposed
1,077,248 bytes of the same shared pages to the compositor. Those pages
are already included in the Paint spare backing column. The measurements
cover the transport and published mappings. Transient system peaks remain
outside the sampled residency. The latency values are close for these KVM
runs. Direct removed compositor ingest copies in this workload.

## Remaining hardware gate

QUAL-012 requires the physical comparison on the designated ThinkPad
P16 Gen 2. The transport default follows that comparison. The development
image still uses copied publication. DESKTOP-008 retains its specified
physical checks. VM-003 remains nonblocking and FS-010 remains assigned
to M45a. PAYLOAD-001's ongoing ABI maintenance applies.
[ThinkPad debt](../../debt/QUAL-012.md) · [Trace collection](../../../docs/GRAPHICS-SURFACES.md#mixed-workload-trace-export)

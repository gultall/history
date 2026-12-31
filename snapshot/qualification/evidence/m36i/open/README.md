# M36i replacement window establishment qualification

R36I-04 reviews `518fa4cb6ac9df88491ea2dc02ec0edfcf22706c` and is recorded at `abf4c309`. The accepted base is `1a5f1ef8c366e9f8350c7e38d65611e64a49923a`. Production source is from `9bba2a77`, following the initial correction at `fc5ad4ae`. The send-pressure fixture is from `6dbdbed7` and the acknowledgment check is from `32ac1ad4`. [Independent review](../../../../MILESTONE_REVIEW.md) · [Presentation contract](../../../../docs/M36i-IMPLEMENTATION.md#copied-presentation)

## Correction

Paint previously handled replacement CONNECT exhaustion, then propagated the replacement WINDOW_OPEN send error through the worker that owned the document. Extended IPC can return ENOMEM before staging the title and icon. Paint now keeps its replacement state until the first full upload acknowledgment. Temporary establishment failures retire the scoped client and its watchdog attempt before the existing allocation-free wait. Lost staging also retires the connection. Known image preparation and publication allocation refusals continue on the same connection under heartbeat and retry. Paint keeps the document, the last whole-edit Undo and the pending discard decision in the worker. Each fresh connection publishes from the same canvas. The production change is private to Paint and uses the existing client, process wait, IPC and compositor interfaces.

The window is absent until a replacement publishes. Retries continue at a bounded rate while transient pressure persists. The existing terminal error and cancellation paths still apply. The desktop server and native ABI qualification from the previous round apply to their original interfaces. The prior Paint runs and timing measurements describe the reviewed executable. The installed cases here refresh the affected evidence. [Previous detached-delay evidence](../delay/README.md)

## R36I-04 guest regression

Both corrected runs held the original publication reply, refused bulk and ordinary replacement admission, refused the admitted replacement's opening send, and refused the next attempt's bulk staging send. The opening retry took 1.019 s in each run. The staging retries took 1.078 s and 1.074 s. Each final connection survived two further scratch refusals, published a full image and recorded the matching acknowledgment. The driver compared the full 512 × 288 viewport with the original published image. Undo restored the entire pre-blue-edit viewport. In the separate close run, Enter closed the recovered window through its pending discard confirmation.

The reviewed-code control used the same probe, driver and enrolled fixture. It observed the first image, held reply, both admission refusals, successful readmission and the opening ENOMEM. It then timed out after 35 seconds waiting for the second window publication. The staging fault remained unarmed in that guest because the worker exited after the opening failure. [Guest and trace records](recovery-records.txt) · [Published drawing](published-before-reply.png) · [Recovered drawing](recovered-image.png) · [After one Undo](recovery-undo.png) · [Pending discard honored](close-request-honored.png)

## Installed verification

Linux ran QEMU 11.1.3 with host KVM and four vCPUs on separate disposable disks. The sandbox failed to mount its temporary directory with a quota error. The host KVM read/write check succeeded after escalation. Formatting, 94 focused Paint and window-policy Rust tests, configured Paint Clippy in production and trace configurations, and Python syntax checks passed. The production package matched `config/version.jsonc`. Installed drivers checked **Milestone 36i** in splash pixels.

| Image | Installed check |
| --- | --- |
| `production.img` | Paint launched from Programs and search. Drawing, erasure, shape and text Undo, PNG persistence, Image Viewer, Save As, denied Save and retry passed. The M36h regression passed both accounts, separate rapid captures and native viewer pixel comparison. |
| `copied.img` | The same Paint workflow passed with ordinary copied transport asserted. |
| `resize.img` | The live window survived repeated allocation refusal across its idle lease. Saved PNG and whole-edit Undo pixels matched. |
| `reject.img` | Explicit malformed-patch rejection preserved image and pending damage. An empty batch submitted zero regions. |
| `interrupt.img` | One region succeeded before the second returned -11. The first full repaint after mode recovery included the concurrent edit. |
| `timing.img` | Virtio and GOP timing passed. Paint's stroke-end record supplied the delivered-motion denominator. The driver matched the delivered inputs to actual software output and verified foreground Terminal input during Scopa animation. |

Each timing run injected 160 motion reports.

| Completion source | Delivered / matched | Distinct completed frames | p50 / p95 (ms) | Empty / interrupted during stroke | Scopa revisions |
| --- | ---: | ---: | ---: | ---: | ---: |
| Virtio fenced transfer and flush | 157 / 157 | 26 | 17.34 / 51.53 | 0 / 0 | 34 |
| GOP framebuffer writes | 160 / 160 | 39 | 14.33 / 25.74 | 1 / 0 | 60 |

[Virtio measurements](timing-virtio.json) · [GOP measurements](timing-gop.json) · [Guest outcomes](desktop-records.txt) · [Fingerprints](fingerprints.txt)

## Reproduction

Use the image-build and driver matrix from the admission qualification for the production, copied, resize, rejection, interruption and timing images. Use workspace-backed `TMPDIR` as needed. Build with `python3 tools/ponderosa.py build --system --system-image IMAGE`. The isolated archive builds supplied the flags from `.cargo/config.toml` once through `RUSTFLAGS` to avoid inherited duplicate linker configuration. [Image matrix](../admission/README.md#reproduction)

Apply the send-pressure patch in an isolated archive. Build with `PONDEROSA_M36I_TRACE=1 PONDEROSA_M36I_FAULT=lost-admission PONDEROSA_M36I_PAINT_ALLOC=recovery`. The patch reads the desktop protocol version and operation at the extended-send staging boundary. It returns ENOMEM once on the second Paint WINDOW_OPEN and once on the next attempt's first acknowledged bulk DATA packet, scoped to the Paint task. The installed guest runs are:

```sh
python3 tools/qualify_m36i.py IMAGE build/m36b-verified-windows/boot.img OUT --accel kvm \
  --case lost --expect-admission-refusal --expect-recovery-refusal --expect-send-refusal
python3 tools/qualify_m36i.py IMAGE build/m36b-verified-windows/boot.img CLOSE_OUT --accel kvm \
  --case lost-close --expect-admission-refusal --expect-recovery-refusal --expect-send-refusal
```

Build the reviewed revision with the same patch and options and use the current driver for the negative control. The first fixture iteration read the version word as the operation and reached no refusal. That setup run was excluded. The diagnostic kernel patch is applied only to the images for the send-pressure cases. [Diagnostic patch](send-pressure.patch)

The designated ThinkPad was unavailable. QUAL-012 is due before M36j acceptance under the founder-approved combined gate. DESKTOP-008 retains its physical follow-ups. [QUAL-012](../../../debt/QUAL-012.md) · [DESKTOP-008](../../../debt/DESKTOP-008.md)

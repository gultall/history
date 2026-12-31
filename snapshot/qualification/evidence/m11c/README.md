# M11c implementation evidence

Submitted capability: **Userspace keyboard line input and synchronization**.
Branch `milestone_11c_dev`, accepted M11b base
`ed17e02c168d22626f9afe6c4aacfb15bd3fd7c8`. Executable implementation is committed
through `27dd207`; this directory and the final handoff add evidence/documentation.
No independent acceptance, tag or publication is claimed.

## Executed checks

| Check | Observed result |
| --- | --- |
| `just test` | PASS: 20 Rust tests, 30 Python tests, including sanitized C consumer logic and negative harness validation |
| `just fmt` | PASS |
| `just lint` | PASS: qualification C/Rust payload builds, core and all six configured kernel Clippy variants |
| `rustfmt --edition 2024 --check payloads/lib/ponderosa.rs` | PASS; library unchanged |
| Focused real-keyboard qualification, 1 CPU | PASS, exit 33, 33.814 s |
| Focused real-keyboard qualification, 4 CPUs | PASS, exit 33, 33.481 s |
| Inherited full regression, 1 CPU / 128 MiB | PASS, exit 33, 45.930 s |
| Inherited full regression, 4 CPUs / 128 MiB | PASS, exit 33, 26.393 s; host vCPU overlap 2.004 |
| Full normal image build and 1-CPU keyboard/framebuffer demonstration | PASS, 8.371 s; host stopped normal VM after observation |
| Same normal image, 4 CPUs | PASS, 7.842 s; host stopped normal VM after observation |
| Same normal image, 4 CPUs with no virtio keyboards | PASS: count zero and explicit error observed in framebuffer |
| Freestanding C stack-usage inspection | PASS: largest reported frame 440 bytes; compiler-inlined discovery included, nested report validator 184 bytes |
| Physical ThinkPad | Not executed; M11–M14 are QEMU-only, physical integration at M15 |

Commands actually run are in `checks/` logs and each run's JSON command array.
Focused runs use `python3 tools/qualify_m11c.py --cpus N` (or `--no-build` for the
already-built image). Normal runs add `--normal`; absence adds `--no-keyboard`.
Inherited runs use `python3 tools/ponderosa.py qualify --single --cpus N --ram 128`.
All use pinned QEMU 11.1.3, q35/multithread TCG, qemu64 and pinned OVMF at 128 MiB.
The last built disk image is the normal image.

## Real guest behavior and pixel evidence

Focused qualification runs the actual consumer source with timing/allocation
checkpoints, two independently routed real virtio keyboards and normal VFS/ioctl/
read/console interfaces. Host QMP provides key transitions only. Observed coverage:

- Both readers enumerate two sources and identify their distinct path/source.
  Shift/Caps/Num held before the first open are installed from observed state;
  held lock keys do not toggle at initialization. `Aa` is the initial result.
- Independent readers preserve different modifier/toggle histories. Duplicate
  lock downs do not double-toggle. Shift/Caps/Backspace produce expected text;
  empty Enter is accepted. Explicit repeat value 2 is covered in host logic tests:
  the current real QEMU keyboard backend emits 0/1, not explicit repeats.
- Pre-Enter captures are byte-identical to their before-typing captures. A
  failed 4096-to-8192-byte growth discards through Enter without echoing a
  truncated line. The subsequent 4100-character line grows and echoes fully.
- The consumer pauses with an unfinished report and a partial `old` line while
  real input overflows its independent subscription. Lost Caps/Num pairs and
  Shift/lock keys held across resynchronization exercise the reset diagnostic
  and held-key restoration. Subsequent visible text is `AaA7`, with lock keys
  requiring release/fresh down and Num initially reset off. Partial text is absent.
- Production transport failure removes the selected node and wakes the reader,
  which reports disappearance and discards `gone`. The other reader echoes
  `survivor` and is then cancelled. Frames return exactly; slab accounting returns
  exactly after including the four reclaimed namespace owners (Link, Membership,
  one Name segment and Inode). No population cap or weakened leak check is used.
- Normal 1/4-CPU boots omit A/B/C, print count/selection, and continue the finite
  C/Rust filesystem and IPC/shared-synchronization workloads while input blocks.
  The absent-source normal boot visibly prints count zero and its error.

Framebuffers were decoded against the actual existing font and checked by the
host; representative normal, held-state, recovered-line and removal captures were
also visually inspected. PNGs are lossless conversions of QMP P6 captures; raw
captures remain under `build/m11c`, with their SHA-256 recorded here. Text siblings
are glyph decoding results, not replacement guest output. Wrapped console rows
can retain older output until reused; no scrolling or new console semantics are
claimed. Raw serial logs retain firmware CR/ANSI bytes and decoded text retains empty
framebuffer rows; these evidence artifacts are excluded from source whitespace
checks. The inherited M2 splash/version text is unchanged: version configuration
maintenance begins at M12c.

## Provenance and limitations

`result.json` records command, image/ELF/firmware hashes, source commit and dirtiness,
plus focused source hashes. The four-CPU focused run predates the final code
commit; its source hashes match that committed implementation. One-CPU focused
and normal runs identify `27dd207`; dirty state reflects evidence files. The
final host harness differs from the earlier passing run only in avoiding a final
key release after the guest has exited. Every stored passing result's source
hashes were compared with the final files. `source-sha256.json` records the wider
executable/build inputs; `source-state.txt` records the implementation checkpoint.

The inherited suite covers VM/commitment/demand faults/OOM, VFS/ramfs/ELF, device
transactions, IPC/attachments, mutex/semaphore, task retirement and the M11b
nested-wait regressions on one/four CPUs. No earlier qualification result is
relabeled as newly executed. No new M11b transport qualification or physical
execution is claimed. Silent upstream virtio loss remains the accepted observed-
state limitation; per-subscription recovery does not reconstruct physical state.

Exploratory failures are retained in `exploratory/`: an initial long input stream
did not reach the growth-failure marker; progress observations and bounded QMP
batches made the test reliable without asserting lossless transport. A pixel
assertion initially matched the inherited A workload's old output. The initial
cleanup assertion omitted four namespace objects correctly freed by removal.
The first four-CPU host run sent a key release after the successful guest had
already exited; the finalized harness ends injection with that last Enter press.
These are failed exploratory checks, not passing acceptance evidence. Early
normal exploratory runs also corrected inherited marker spelling and disabled
LeakSanitizer's unsupported ptrace check; Address/UB sanitizers pass with leak
checking disabled. Consumer ownership is checked in the actual guest.

No mandatory M11c runtime demonstration remains unverified in QEMU. Independent
review owns acceptance and any finding disposition. Debt schedules and the
M12d/M17 input-authority gates remain unchanged.

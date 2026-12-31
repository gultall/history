# M8c implementation evidence

Final executable source is local commit `638b70d` on `milestone_08c_dev`, based
on accepted M8b `4b4b6c64effe17d201d475d223a30b42aab60eaf`. Acceptance is not
claimed. ThinkPad execution was unavailable and no M8c hardware waiver is assumed.

- `guest/`: final `just qualify-m8c` serial transcripts, exact QEMU commands,
  case results and the harness manifest. One/four CPUs, 128 MiB, pinned q35,
  multithreaded TCG, qemu64 features and OVMF. Both exited 33 and passed.
  Runs took 39.71/19.90 seconds. Four-CPU overlap ratios were 2.005 for the
  parallel workers and 2.617 for VM work. Final M8c frame baselines were
  31224/31148. Earlier inherited suites and the new required M8C markers passed.
- `qualification.log`: final recipe output. The source was tested immediately
  before the final source commit; the raw harness manifest faithfully records
  preceding HEAD `3edaa73` and dirty source. `source-fingerprints.json` identifies
  the committed executable inputs at `638b70d`; subsequent changes are only the
  handoff and evidence. Raw manifests are retained without rewriting their state.
- `checks.log`: final `just fmt`, `just lint`, `just test`, standalone Rust format
  check and `rustc -D warnings` library compilation. All passed: 16 Rust core tests,
  21 Python tests, all configured kernel Clippy variants and both payload languages.
- `build.log`: final normal `just build` passed. `normal-artifacts.json` records
  its kernel/image hashes; `source-fingerprints.json` covers executable source,
  wrappers, tools, locks and vendored boot inputs.
- `normal1/`, `normal4/`: final serial, QMP observer results and manifests.
  Commands were `python3 tools/demo_m1.py --expect-ipc --expect-semaphore
  --expect-mutex --expect-commit --expect-demand --cpus N --ram 128 --seconds 0
  --output build/m8c-final-normalN`, N=1,4. The four-CPU run also used
  `--width 1600 --height 1200 --capture-splash`. Both observers passed, requiring
  private reply and shared-object delegation, named transactions and inherited
  VM/commitment/demand/thread/semaphore reports. Host tools only observe the guest.
- `normal4/framebuffer.png`, `splash.png`: lossless conversions of guest QMP PPMs
  for storage. Visually inspected: splash, CPU/RAM summary, ATTACH, IPC,
  SHARED_SYNC, commitment, sparse demand, mutex/semaphore reports and A/B/C visible.
- `pixels.json`: `python3 tools/check_framebuffer.py
  build/m8c-final-normal4/framebuffer.ppm build/m8c-final-normal4/serial.log`
  passed all 307200 checked boot-summary pixels. This is not a pixel check of
  later report rows; those were inspected visually and required in serial.

Guest coverage includes each measured creation/send-preparation failure site,
capacity/full/closed errors, duplicate/rightless/reduced grants, unsupported types,
identity after name replacement, absent unlink provenance, queued last-RECEIVE,
zero-memory receive/retry/cleanup, pending-table invisibility, fresh IDs after
rollback, identity exhaustion, real receiver cancellation before/after output,
postpublication close/slot reuse and receiver death, sender death and last-source
close after export, cancelled graph-owner retirement, a hidden directory-binding
retention cycle, concurrent mutual-cycle rejection, iterative depth-384 destruction,
and a real Rust zero-byte/zero-frame delegated semaphore caller.

The initial normal demo failed because a byte-only worker could encounter the
other worker's attachment request. A dedicated named service queue fixed that
application protocol. Intermediate test authoring failures (visibility, Rust
panic-format linkage, invalid binary name fixture) were corrected before the
final runs. Earlier runs are not substituted for final evidence. No physical
hardware execution, independent acceptance, push, merge or milestone tag occurred.

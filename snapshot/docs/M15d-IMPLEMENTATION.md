# M15d: Interactive manual paging

Implementation branch: `milestone_15d_dev`, based on accepted and remotely
verified `milestone_15c`, `4bb1d85f1810ba80816071edf294107e511bd100`.
The founder released the recorded implementation hold in this session. This
records implementation contracts, not milestone acceptance. The founder has since
[confirmed ThinkPad validation](../qualification/evidence/m15d/physical/founder-confirmation.md)
after receiving the hardware procedure. That confirmation covers the pre-correction
image only; R15D-01 requires fresh physical restoration confirmation. Independent
review remains required.

## Integration and foreground convention

Init's `default-seat-control` configuration name accepts exactly rights 10,
SUBSCRIBE|DELEGATE, and borrows its existing seat control. Existing `default-seat`
rights 4/20 still allocate fresh subscriptions at launch/respawn. Distinct masks
identify these private configuration roles; directory grants use only bits 0..1.
Init preserves configured grant array order. The normal shell validates exactly
two slots: subscription type 10 rights 20, then control type 9 rights 10.

Every external foreground spawn, independent of command name or metadata, first
creates a subscription with CONSUME|DELEGATE=12. Spawn receives one attachment
with only CONSUME=4, installed as child slot 0/type 10. The shell closes its
private temporary handle after success or failure and waits on the completion
handle. Subscription failure does not publish a child; spawn failure closes
private authority; wait paths close the completion handle. Capability identity
and lifecycle remain the existing seat/process contracts.

The shell marks successful child publication separately from exit status. When
execution returns, the editor commits SYNC, clears pending assembly and line
state, resets held-key translation and updates Caps/Num indicators before
printing a prompt. It skips the old report suffix and old sequence/time update:
a command-ending Enter can occur before additional events in the same report.
Typeahead produced while the child ran is deliberately discarded. Builtins do
not establish this new boundary. SYNC failure is diagnosed and the input loop
exits without emitting a misleading usable prompt; init can respawn the shell.
Filesystem C/Rust and A/B/C retain their no-grant init contract and also accept
the optional standard foreground grant when launched from the shell.

Independent subscriptions duplicate input. Shell wait/SYNC is coordination,
**not exclusive input ownership or revocation**. A surviving child can retain
its subscription. Children receive neither SUBSCRIBE nor OUTPUT nor DELEGATE.
Nested interactive shells/background input policy remains outside M15d. The
accepted temporary mechanism must be replaced by M15e; no M15e mechanism is
implemented here.

## Pager and input

`commands/man.c` retains metadata selection, validation and semantic formatting.
Explicit `--plain` never queries geometry, controls presentation or reads input.
Default output selects plain mode at 80 columns when geometry is unavailable,
rows are fewer than two, or the optional type-10 rights-4 grant/INFO is unusable.
Otherwise the layout uses the queried width and `lib/manual_pager.c` displays
at most rows-1 content lines with the last row reserved for status.

Prepared M15c rows contain complete controls and reset styles at row boundaries;
all author-supplied controls remain sanitized by the existing renderer. The pager
indexes row offsets, removes each row's terminal newline and paints with absolute
positioning and line erasure. It leaves the status row's last cell unused because
the current terminal eagerly wraps. Page Up/Down and Space move rows-1 lines;
arrows move one line; positions clamp between zero and the last full page. A
short manual still waits for `q`. Numeric buffers have proven u64 digit bounds;
status storage is bounded by three u64 numbers plus fixed ASCII labels, not a
resource population ceiling. UTF-8/plain, table and styling semantics are unchanged.

`seat_keyboard.h` extracts the existing shell consumer's inventory SYNC,
whole-report validation and per-source key translation. Each including consumer
has private state owned by its sole continuation; no shared userspace mutable
state, global execution lock or new kernel synchronization is introduced. Reports
are funded to the seat's reported queue capacity. Only completed reports with
valid source, sequence, timestamp and coherent aggregate modifiers can act.
Split reports have no partial navigation effects. Overflow/membership invalidation
resets assembly, commits SYNC and repaints. Other read failures exit through
cleanup. All input goes through existing calls 29/37; no raw device discovery,
input manager or parallel event path is added.

A separate fallible per-source bitmap suppresses every key held at the latest
snapshot until release. Fresh presses/repeats then follow existing translation
rules. A resynchronization can grow inventory and suppression storage when
membership grows. Failures preserve owned storage for cleanup and return an
allocation/input error rather than continuing with a partial snapshot.

## Ownership and presentation failures

The command owns its parsed bundle and complete rendered text. The pager borrows
that text and the input handle, owns the row index/report/snapshot/suppression
buffers and releases them on every return. The command closes its valid input
handle after pager completion or preparation failure. Kernel startup resources
also remain subject to normal process teardown. Preparation grows through
existing checked, fallible allocation interfaces; no new fundamental population
limit or allocator is introduced.

All layout, row index, report and initial input buffers are funded before the
first control. Painting, numeric/status formatting, cleanup and static diagnostics
allocate nothing. Active SYNC growth is explicitly fallible and converges on
the same cleanup path. `manual_bytes` reuses bounded ordinary console writes,
retries positive short writes and rejects zero/error/impossible acknowledgments.
Presentation is marked dirty **before** attempting recovery controls. Every dirty
exit independently attempts CAN/reset/show, cursor placement and status erasure.
Recovery ends with carriage return rather than newline: scrolling while the
cursor occupies the bottom status row would preserve that status one row above
its erase target (R15D-01). Absolute placement and erasure then leave the bottom
row ready for the prompt. All parts are attempted even when an earlier cleanup
write failed.

Operation and restoration outcomes remain separate. Exit 0 means successful quit
and unchanged/restored presentation, 1 an operation error with unchanged/restored
presentation, 2 invalid invocation, and 3 failed restoration taking precedence
over any operation result. Primary and restoration diagnostics use static storage
and direct writes. A failed device may reject those diagnostics too; status 3
still reaches the parent. The transport guarantee remains byte acceptance by at
least one sink, not display readback. Pixel tests corroborate successful paths.
No saved screen or arbitrary previous style is promised. Forced termination,
fault/OOM preventing cleanup and interference from unrelated writers remain the
accepted shared-console limitations for M15e.

## ABI and debt disposition

No syscall, wire descriptor, error contract, register location or clobber changes.
The C/Rust libraries and living syscall reference now document the foreground
startup convention. Existing calls 0/13/29/37/38/39/42/44 and their wrappers remain
consistent; no wrapper signature/descriptor edit is needed. Command prose and
ELF metadata are rebuilt from the same definition. PAYLOAD-001's continuing
maintenance obligation is satisfied; this is not a new kernel ABI.

Reviewed applicable records: ALLOC-002/HANDLE-001 before M17 or earlier observed
pressure, FS-002 before M23/scaling pressure, ENV-001/002/003 before M27 and
API-001 before M47b. This bounded-lifetime pager adds no long-lived IPC client
service, significant payload pressure or observed population-scaling trigger.
No debt is declared closed and no blocking condition was reached. Existing
ELF-001 inspection and PAYLOAD-001 maintenance obligations remain satisfied.
Prior M15c review observations are addressed locally through conventional new
helper formatting and contributor instructions using the established just recipes;
unrelated Markdown implementation formatting is outside this change.

## Validation and reproduction

Use `just test-manual-paging`, `just test-command-metadata`,
`just test-manual-rendering`, `just test-shell-variables`, `just fmt` and
`just lint`. Targeted host adapters execute the production command and input loop
under ASan/UBSan with live allocation/handle counts. They cover page boundaries,
held keys, split/stale report boundaries, subscription/spawn/wait failures,
preparation allocation sweeps, active inventory/suppression allocation failures,
short/failed output and failed cleanup with distinct status 3. Plain fallback
and unchanged metadata/parser/layout behavior remain covered.

`just qualify-m15d` builds opt-in error fixtures and drives actual init/shell
paging on one-CPU virtio and four-CPU PS/2 (without HPET). The host only types real
hardware transitions and observes output/pixels. Guest adapters inject only the
selected read/SYNC/output/allocation failure, never key records or manual content.
Actual active growth allocation failures are covered by the host production-code
adapter; the guest active-memory case injects ENOMEM at the SYNC boundary.
`python3 tools/qualify_m15d.py --cpus 4 --normal` rebuilds without fixtures.

Executed results and exact artifacts belong in `MILESTONE_HANDOFF.md` and
`qualification/evidence/m15d/`. Historical milestone scripts describe their tagged
behavior; nonpaged M15c demonstrations do not describe the M15d default command.
The [physical checklist](M15d-HARDWARE-TEST.md) and subsequent founder confirmation
record the ThinkPad qualification separately from agent-observed QEMU results.

# BOOT-001: retained Limine startup memory

Status: resolved by independent M5 review (2026-11-08), implementation through
651d51362c5c04afd47970cbdbc81cbc485f5b11. Original deferral and resolution
condition are retained below; see MILESTONE_REVIEW.md and m5-review evidence.

M0 permanently reserves bootloader-reclaimable RAM, including response storage and
obsolete loader page tables/stacks. This noticeably reduces free RAM in small
guests. Retention is safe under the approved handoff contract and does not impose
a runtime resource ceiling, but retaining this memory indefinitely is wasteful.

Resolve before M5's committed-memory/OOM qualification: copy remaining handoff data
into fallibly allocated kernel-owned structures, acknowledge each CPU's last loader
reference, and reclaim only after that boundary. Keep ACPI and firmware reservations
separate. Delayed APs must never observe reclaimed entry state. Do not claim this
debt closed until the reviewer validates reclamation and low-memory regressions.


## M5 implementation supplied; independent validation pending

The M5 branch supplies a fallible page-backed copy of the memory inventory and
ACPI root scalar, using permanent owned CPU/framebuffer records for the other
retained information. Every CPU's online release follows stack/root and descriptor
adoption; the BSP acquire-observes all acknowledgements before disabling loader
request access and reclaiming complete kind-5 pages. Firmware/ACPI remain reserved.
Qualification injects snapshot and multi-page partial-build failures, delays APs,
poisons returned loader pages, checks the exact frame increase, and repeats actual
OOM, zero-free retirement and ownership regressions with reclaimed pages managed.
See `docs/M5-IMPLEMENTATION.md` and the M5 handoff for executed evidence. This
supplies the remedy at the original M5 deadline; it does not declare debt closed.
Independent review must validate reclamation and low-memory regressions.

## Independent resolution

Source review verified fallible owned inventory construction/rollback, value-owned
retained metadata, all-CPU post-pivot release/acquire acknowledgement, global-loader
TLB flushing, and one-time transfer of complete kind-5 pages only. No reviewed
consumer uses a loader reference after the handoff boundary. ACPI/firmware,
framebuffer, kernel and partial boundary storage remain reserved.

Independent 1/4-CPU 128 MiB and 4-CPU 2560 MiB qualification passed snapshot
failure injection, three-page rollback, delayed-AP acknowledgement, poisoned
loader reuse and exact reclaimed-frame deltas (12,927 / 13,030 / 13,033 pages).
Actual OOM, committed survival, ownership checks and exact frame/accounting
recovery passed after reclamation. Both low-memory cases also passed zero-free
failed-shell/process retirement. The founder explicitly approved QEMU-only
acceptance for M5; no physical validation is claimed. The original M5 obligation
is satisfied and no remaining condition blocks closure.

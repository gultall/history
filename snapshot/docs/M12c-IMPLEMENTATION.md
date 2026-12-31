# M12c: Real startup-stage reporting and OS version display

Local implementation pending independent review. Base: accepted M12b
68c607a4d1451028a2dab46ef53f25a06bad8fde; branch `milestone_12c_dev`.

Kernel stages follow page-table adoption, clock/device initialization and processor
startup. Bootstrap init reports configuration discovery, launches, completion
observations and waiting for startup work through native call 41. Direct startup
services can report informational stages/failures through that same call; the
keyboard reader reports actual input readiness. Only bootstrap init can release
the splash. The [syscall reference](SYSCALLS.md#call-41-startup_report-m12c)
defines authority, validation, failures and both language wrapper obligations.
Reporting authority is immutable process state assigned before publication; it
is neither inherited by grandchildren nor acquired by reopening `/bin/init`.

Service startup defaults to successful runnable publication, preserving existing
init behavior. Optional `"startup": "completed"` requires a successful exit before
overall startup completion; allowed only with `once` or `fatal_nonzero`. This
adds a boot-completion requirement without changing launch order or supervision
policy. All services are still launched before waiting. A failed required one-shot
is fatal even under `once`. Normal filesystem/IPC demos use this setting. Init
waits through the existing completion wait set, without polling. Long-lived services
such as keyboard retain launch-based completion; their stage reports are
informational, not a readiness handshake. M35 can extend the reporting operations
when session startup needs additional phase semantics.

The kernel retains exclusive rendering ownership. The original artwork occupies
the top 240 physical scanlines; diagnostics scroll beneath it from the first boot
message. Modes smaller than 320x320 use text fallback. Status updates cover only
the seven status scanlines, in bounded twelve-pixel critical sections. A sleeping
mutex serializes report/finish operations; ordinary console output does not take
it. Completion clears artwork in bounded cells and removes the console's top
reservation without clearing diagnostics or resetting its cursor. The console
then scrolls over the full screen. Panic uses existing nonblocking emergency sinks;
serial remains the full diagnostic record. Qualification images without init
release artwork during kernel setup and retain the inherited test console.

## Authoritative version and early handoff

`config/version.jsonc` contains exactly `{"version":1,"label":"Milestone 12c"}`.
The version schema currently accepts strict JSON, a JSONC subset, with no extra
keys, comments or trailing commas. Label is 1–40 printable ASCII bytes. The bound
fits the splash label region; it does not constrain OS resources. Update this file
to the assigned milestone, including subdivision suffixes, at every milestone.

`tools/gultall.py payloads/build` snapshots the file once to `build/version.jsonc`,
packages those exact bytes as `/etc/version.jsonc`, and derives `build/version.rs`
for the early kernel renderer. Cargo tracks both generated includes. No separately
maintained splash version exists. Rebuild using `just build` after editing; running
an existing image does not reread host configuration. `GULTALL_VERSION_CONFIG` can
select a test input without changing the authoritative checked-in source.

Missing input is packaged as empty bytes; missing or invalid data derives `None`,
displays `Version unknown`, and prints `VERSION ERROR` to both diagnostic sinks.
Boot continues for diagnosis. Other host read errors fail the build. Invalid raw
bytes remain inspectable in `/etc/version.jsonc`; no valid version is fabricated.
The development label is not milestone approval.

Reproduction: `just build`, then `python3 tools/qualify_m12c.py --cpus 1` and
`--cpus 4`. The harness boots real altered init/service/version configurations,
captures and checks guest pixels, and restores/builds the normal M12c image.
Physical validation is deferred to M15 under the approved M11–M14 schedule.

Debt audit: FS-001 is due before M13; FS-002 before M23; HANDLE-001 and ALLOC-002
before M17. No earlier trigger was demonstrated by this workload. Resolved debt
and M12a wake-publication corrections remain intact. No debt is declared closed.

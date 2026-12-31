# M06 host console cursor correction

Local branch `M_06_dev`, parent +54 `044f46af3b1cfbc3a6cbe16ae14b59a0bd19b9b1`. Local-only corrective implementation; no milestone acceptance, publication or tag.

`ProtectedDisplay.frame()` called `_layout()` for every trusted prompt. `_layout()` emitted DECSTBM even when the terminal height had not changed. VT terminals home their cursor when scrolling margins are set. The subsequent status-row save/restore therefore saved the already-homed cursor, and later body output overwrote the first screen line. This also let ordinary body text land on the reserved status row.

Configure margins and position the body cursor only on initial entry or an actual height change. Status refreshes continue to save/restore the current cursor and read the current width. Guest cursor/control escaping and raw trusted-frame selection are unchanged. This is a host Python renderer change; the existing system image and working disks require no rebuild or reprovisioning. Restart the console process to load it.

The regression uses a small independent VT screen model for the bridge's emitted sequences, including DECSTBM's cursor-home effect. It exercises login/password/authenticated/command prompt transitions, separate body lines and an escaped application cursor-control attempt. The prior renderer fails at the first prompt refresh (cursor0,0 instead of7,0); the corrected renderer preserves all three body lines below the protected row. All15 focused protected-console tests pass, including real PTY no-echo/input-restoration cases.

An actual `tools/m06_console.py` process under an80x24 host PTY and KVM CPU1 logs in, executes two native echo commands, observes CRLF for both, logs out and verifies exactly one margin configuration. Password bytes are checked absent before saving the terminal trace. Image893f87291868e5d348538909a0c71a37e5600bd830f691b6d0142d7a212a67a7 is unchanged. This is automated interactive-path evidence, not a human acceptance trace.

The initial smoke driver sent input before the host's trusted prompt frame and lost typeahead to the existing intentional prompt drain. It was interrupted and its sanitized trace is preserved separately. The corrected driver synchronizes protected input to the host status-frame labels and completes. No password, working image or captured native account state is included.

`check.log`, `build.log` and `source-guard.json` record the required current frozen-source checks after the focused fix. No unchanged broad native qualification matrices were repeated for this host-only change. TD-003 implementation/independent-review obligations, TD-001's M07 boundary, and the earlier handoff's human/native fault-injection coverage limits remain unchanged. No debt item is closed or weakened.

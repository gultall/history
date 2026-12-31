# Independent M12c evidence

Implementation `5fe3127737d2d3a94cf4d9c5113a28b116fce2ee`, accepted base
`68c607a4d1451028a2dab46ef53f25a06bad8fde`. `source.json` records verified
source fingerprints and tool versions. Runtime matches `4dacac6`; later
implementation changes are handoff/evidence only. Dirty flags in regression
records reflect reviewer files, not changes to implementation sources.

All commands ran from the repository root:

| Command | Observed result/evidence |
| --- | --- |
| `just test` | PASS: 23 Rust/39 Python; tests.log |
| `just fmt` | PASS; fmt.log |
| `rustfmt --check --edition 2024 payloads/startup.rs payloads/lib/ponderosa.rs` | PASS; empty payload-fmt.log |
| `just lint` | PASS, all configured variants; lint.log |
| `just qualify-m12c` | Five one-CPU cases PASS; later terminated with exit 143 during four-CPU execution; qualification.log |
| `python3 tools/qualify_m12c.py --cpus 4` | Five cases PASS and restored build; qualification-cpu4.log |
| `just qualify-m12a` | PASS on 1/4 CPUs, guest exit 33; process.log and process-cpu* records |
| `python3 tools/qualify_init.py --cpus 4 --case parse_order nonzero_bad respawn_zero file_allocation spawn_failure race_publish` | Six PASS; init.log and init/ |
| `just build` | PASS, normal image restored; build.log |
| `python3 qualification/evidence/m12c-review/normal.py` | Normal 1/4-CPU boots PASS, initial serial harness failure; normal-initial.log and normal/cpu*/ |
| `python3 qualification/evidence/m12c-review/normal.py --serial-only` | Corrected final run PASS; serial.log and normal/serial/ |
| `python3 qualification/evidence/m12c-review/archive.py` | 38 lossless framebuffer conversions; conversions.json |

QEMU uses q35, multithreaded TCG, 128 MiB, one/four CPUs and repository OVMF.
Per-guest records retain commands and image hashes; process records also hash
firmware. Normal records hash image, kernel and packaged version. cpu1/ and cpu4/
include actual service configurations and alternate/invalid version inputs.
Missing input is absent by design. All recorded successful results were inspected.

Startup assertions inspect actual version/stage pixels, guest-read packaged-byte
checksums, C/Rust report calls/errors/authority, delayed work, fatal diagnostics
and terminal EALREADY. Captures retry a preemptible partial render until pixels
match a committed stage; host tools do not fabricate stages. Normal kernel-entry
captures match Milestone 12c and Kernel entry. Input assertions cover discovery,
no echo before Enter, hello and Shift/Caps/Backspace yielding AC. The reviewer
visually inspected cpu1/failure/failure.png and normal/cpu4/editing.png.

The initial serial launcher omitted the keyboard required by normal init policy;
its expected fatal transcript is retained in normal/serial-no-keyboard/. A retry
read that old log before QEMU opened it; serial-stale-log-attempt.log records this
harness failure. The final harness adds the keyboard and removes the old log
before launch. Only the serial check was repeated, with no production changes.
normal.log and normal-initial.log preserve the initial combined attempt. The
exit-143 combined qualification is not claimed as a complete pass; the separate
four-CPU run supplies the remaining evidence.

Initial sandboxed fetch/SSH attempts failed on protected Git metadata/system
SSH configuration. Escalated fetch and remote inspection succeeded: remote
master and peeled M12b matched the base, and M12c was absent. No automatic
approval rejection remains. QMP runs used authorized local socket access.

Raw PPMs remain under build/. PNG conversion preserves dimensions/RGB bytes;
conversions.json records source/output hashes. Firmware CRLF and blank console
rows are intentional raw evidence. Whitespace checks exclude raw captures.
The full inherited CPU/RAM matrix and all init cases were not repeated because
unaffected mechanisms retain accepted evidence. ThinkPad validation was not run;
the approved M11–M14 schedule requires physical integration at M15.

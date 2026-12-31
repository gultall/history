# M13a implementation evidence

Local `milestone_13a_dev`, accepted M12d base
`254846e35e2dd06c48e47a6d3852626f4a0755be`. Final runtime source is `ee730b5`;
manifest records final source/artifact SHA-256 values. This is implementation
evidence, not independent acceptance. QEMU q35/TCG, 128 MiB, pinned tools/OVMF.
No physical hardware was used; physical integration remains M15.

Executed and inspected:

| Command/check | Result and retained evidence |
| --- | --- |
| `just test` | 26 Rust tests and 40 Python tests passed, `m13a-all-host.log` |
| `just test-shell` | ASan/UBSan lexer/parser/expansion, quoting/escaping/spans, empty args, status and allocation-failure cleanup passed, `m13a-shell-unit.log` |
| `just test-command-errors` | Actual write/cp code, host-only syscall failure stubs: ENOMEM, incomplete write, read error, same-inode no-truncate, handle cleanup; both passed, `m13a-command-errors.log` |
| `just fmt`, standalone wrapper/example rustfmt | Passed, `m13a-fmt.log` |
| `just lint`, explicit seat-tests-only Clippy | Entire configured matrix passed with warnings denied, `m13a-lint.log`, `m13a-seat-lint.log` |
| `python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128` and `--cpus 4` | Both passed, exit 33, full logs/results `regression-{1,4}.{log,json}`. Includes FS-001 crossed-link counts, filesystem long names/mounts/errors/short I/O/races/cancellation/rollback/cleanup, spawn/grants/wait/rollback, C/Rust new-wrapper checks and inherited CPU/VM/synchronization/IPC assertions. |
| `python3 tools/qualify_m13a.py --cpus 1 --no-build` and `--cpus 4 --no-build` after a `PONDEROSA_SHELL_TESTS=1` normal build | Expanded native command probe and real keyboard shell checks passed on both CPUs. Retained `console-*-serial.log`, result JSON and driver output. |
| `python3 tools/qualify_m13a_clock.py` plus corrected `--case unsupported-history --case rollover` | Winter, summer, both sides of spring/fall transitions, advancing seconds, invalid RTC source, unsupported historical conversion and local midnight rollover passed. Per-case serial logs and result JSON retained. Exact transition instants are also host conversion vectors. |
| `python3 tools/qualify_m12d.py --cpus 4 --mode normal` | Retained two-keyboard echo app passed, using the explicit temporary echo service fixture; `m13a-echo-regression.log`. |
| `python3 tools/qualify_m13a.py --cpus 4 --normal-smoke` | Final default image (probe omitted), installed separate files, help/write/cat/now, empty command 127, version splash pixels passed. `default-*`, inventory, packaged version and screenshot artifacts. |
| `just build` | Final normal build passed, `m13a-final-build.log`. Rebuilt `ponderosa.boot.elf` SHA-256 is identical to the final smoke-tested kernel. FAT image SHA differs because packaging updates filesystem timestamps; it is recorded in the manifest. |

The interactive run checks prompt/cwd after successful and failed navigation,
explicit and relative executable lookup, builtin/child/syntax/unknown/unexecutable
statuses, quoting, `$?`, malformed input without execution, `--`, write/truncate/
empty files, copy directory/overwrite/same-file protection, removal/directory
errors, all utilities, zero/invalid/elapsed sleep, clear/home, invalid exit,
Ctrl+D with pending text and empty text, and actual init respawn/statuses.
Native utility probes cover multiple/empty/multiline/unterminated files, option
errors, whitespace counts/totals, large transfers, late cmp differences, I/O
errors and namespace mutations using production APIs. No host tool supplies
missing guest command functionality.

FS-001 forward+reverse scans at 9,000/18,000/36,000/72,000 bytes crossed
4/8/16/34 links respectively, with existing cleanup and filesystem coverage
passing. FS-001 is submitted for independent closure, not marked closed here.

Ordering and failed attempts:

- Initial guest cat faulted because a 4096-byte automatic buffer plus locals
  exceeded the current startup stack page. All command transfer buffers moved to
  process-private static storage; expanded one/four-CPU runs then passed.
- The initial expanded probe build compiled but did not seed its binary in a
  normal image because of the inventory qualification gate. Explicit fixture
  inclusion fixed this; both expanded runs include the real guest probe.
- The first controlled-clock driver correctly observed a historical range error
  but incorrectly demanded advancing text from that fixed diagnostic. Its overall
  invocation failed (`m13a-clock-check.log`); corrected selected-case reruns passed
  (`m13a-clock-remaining.log`). Earlier per-case passes were retained.
- LeakSanitizer cannot inspect processes under this sandbox. ASan/UBSan run with
  `detect_leaks=0`; explicit allocator live counts verify all injected parser
  failure cleanup. No claim is made that LeakSanitizer passed.
- QMP sockets require the sandbox's escalated local execution. The first confined
  QMP launch failed to bind; subsequent authorized local runs passed.
- Final self-review added escaped-invalid-byte rejection and empty-command
  classification after the broad regression runs. Updated parser tests and the
  final normal-image smoke cover them. Rust/kernel sources are unchanged from
  broad regression; no unnecessary broad rerun is claimed after these shell fixes.

Compressed PPM screenshots (`gzip -d -c ... > /tmp/view.ppm`) retain the actual
version, clear/home and final console pixels. `clear-home` decodes to the prompt
at row/column zero with every later row blank. Logs/results originate in `build/`
and are copied here for review; full test drivers remain in `tools/`.

Not run: the full CPU/RAM qualification matrix, every historical init/input
scenario, physical RTC/ThinkPad tests, or a serial-only clear boot. The latter's
EOPNOTSUPP path is implemented/inspected; unsupported control operations are
covered in real C/Rust payloads. No additional hardware or historical-timezone
coverage is inferred from QEMU.

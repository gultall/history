# M17 R17-03 corrective qualification

QEMU 11.1.3 used q35, OVMF, TCG and 128 MiB. Desktop and pointer guests used
clean source `299ac8a57cd7606c096ab93c763ae730080ccdb6`. The final process and
normal build used `1f5cb789a4d29ae4839347d778ea57040d0f41b0`, which changes
only the M9c qualification payload. The focused filesystem build used the
latter source contents with a qualification-only driver selection patch.
The manifest records the source trees, QEMU invocations and artifact hashes.
The version comparison and all ten selected M17 splash captures verified
`Milestone 17`. [Run manifest](results.json) · [Archive fingerprints](sha256.json)

| Check | Observed result |
| --- | --- |
| `just fmt`, `just lint`, `just build`, `cmp config/version.jsonc build/version.jsonc` | Passed |
| `cargo test -p ponderosa-core` | 49 passed |
| `PYTHONPATH=tools python3 -m unittest test_version test_init_config test_command_metadata test_ponderosa test_qualify_m15e` | 50 passed |
| `python3 tools/qualify_m17.py --case input-virtio --case input-ps2 --case authority --case normal --case text` | Each case passed on 1 and 4 CPUs. The cases were invoked separately to fingerprint each image. |
| `python3 tools/qualify_m16_input.py` | Pointer READ/SYNC withdrawal, overflow and recovery passed on 1 and 4 CPUs |
| `python3 tools/qualify_m12a.py --cpus 1` and `--cpus 4 --no-build` | Both exited 33 and passed native process grants, cancellation, wait and partial-funding rollback |
| Focused M9b VFS and M9c filesystem guest integration | Both CPU profiles exited 33 and satisfied the existing VFS and filesystem validators. The first four-CPU attempt failed in the legacy race fixture. |

The input guests exercise explicit revocation before authorization and after
handle installation for both regular files and directories. They check
visibility from another process, EACCES with a successful exclusive retry,
successful handle identity, duplicate EEXIST, and exact resource recovery.
The graphics authority guests preserve PRESENT before ACQUIRE, ordinary
metadata access, denied redelegation and retirement of the old endpoint and
input domain. The normal guests display two independently changing surfaces,
consume real pointer and keyboard events, replace the compositor and restore
a working shell. The text guests validate pager restoration and the packaged
client manual.

## Negative control

The reviewed kernel at `5ffd5708158e639300877343ab3c087dc5093252` with the
archived test-only patch builds and reaches the new file-create checkpoint.
After revocation, the independent observer opens the name while the
creating thread is still paused. The guest prints
`AUTH create leaked a name before returning` and exits the fixture with
status 91. The driver exits 1. Apply the compressed patch to a standalone
export of that checkpoint and run
`python3 tools/qualify_m17.py --case input-virtio --cpus 1`. QMP requires
local socket access. The initial sandboxed socket startup failed before
guest execution. The archived result is from the working QMP run.
[Test patch](negative/native-test.patch.gz) · [Serial log](negative/serial.log.gz) · [Driver log](negative/driver.log.gz)

## Focused filesystem coverage

The standard broad M9 qualification reaches an independently documented
base-reproducible slab assertion before the VFS and filesystem suites.
Used a standalone export with the archived patch to select the existing
M9b and M9c entry points under the device-only diagnostic selector.
The build invocation was
`PYTHONPATH=tools python3 -c 'import ponderosa; ponderosa.build(qualification=True, device_only=True)'`.
Booted the same selected image for both CPU profiles and applied
`ponderosa.validate_vfs_guest` and `ponderosa.validate_filesystem_guest` to its
serial transcripts. The selection patch changes only the qualification driver.

The first one-CPU run used the original M9c fixture, which expected
EOPNOTSUPP for version 2 since before authorized open was introduced.
The committed fixture update distinguishes version 2 with the wrong
size from an unsupported version. The first four-CPU run with that
update passed VFS, error and create rollback checks, then hit an assertion
in the legacy `fs_races` payload. The identical image passed on repeat
through the race and cancellation checks. Both initial failures are archived.
[Selection patch](filesystem/fs-scope.patch.gz) · [First 1-CPU result](filesystem/fs-initial/result.json) · [First 4-CPU result](filesystem/fs-smp-first/result.json)

Physical ThinkPad graphics and pointer qualification is assigned to M20.
This round used only QEMU.

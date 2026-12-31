# M37a Administrator tools and pager qualification

The installed release uses source commit `091a78b0f29e1b133440473a46ed49d0b13675ec`.
The final host driver change at `f719a858` shuts down the disposable guest
before host-side space conditioning. The independent review and earlier
R37A-07 evidence are preserved.

Fedora 45, QEMU 11.1.3 and host KVM. The sandbox hid KVM and the escalated
read/write check passed. Installed guests used 4 vCPUs, 1 GiB and an
800×600 graphical desktop. No physical hardware was available. M37a
has no separate physical gate.

## Commands and expected observations

Build the production image with
`python3 tools/ponderosa.py build --system --system-image build/m37a-owner-tools-release-candidate.img`.
The installed drivers used `build/m36b-verified-windows/boot.img` as the
enrolled input. In the table, SYSTEM is the candidate image and ENROLLED
is that fixture. Append `SYSTEM ENROLLED OUTPUT --accel kvm` to each invocation.

| Invocation | Output directory under `build/` | Coverage |
| --- | --- | --- |
| `python3 tools/qualify_m37a_owner_tools.py` | `m37a-owner-tools-candidate` | Direct sign-in status, enable and disable. Delegation status with configured and empty policy. Byte-exact export, authenticated replacement, denial under the empty policy, and restoration. Audit launch and denial decoding. Foreground pipeline navigation and input handback, redirected byte-for-byte pass-through, delegated child without the owner's keyboard route, existing `man` pager, and ordinary-account audit and policy denial. |
| `python3 tools/qualify_m37a_corrections.py owner-audit` | `m37a-owner-tools-candidate-full` | Exact cursor and decoded audit at zero free blocks, funded inspection records, named recovery command, and persistence after reboot. |
| `python3 tools/qualify_m37a_corrections.py prompt-location` | `m37a-owner-tools-candidate-prompt` | Prior R37A-07 relative ELF, absolute and relative script prompts and actual launch results. Confirmed Milestone 37a splash. |

The native four-vCPU run used
`python3 tools/ponderosa.py qualify --single --cpus 4 --ram 512`.
It passed with KVM and host vCPU overlap 1.732 at clean source commit
`7ae16aaed5624e4b3718fbc7a3041d20d501457b`. The later change adjusts
report lines and pager hints. The [manifest](native-manifest.json)
records the exact arguments and hashes. The native image was archived at
`build/m37a-owner-tools-native/ponderosa.img`; the previous default
image and run directory were restored after qualification.

`just fmt`, `just lint`, `just test-manual-paging`,
`just test-command-metadata`, `just test-shell-rust`, and 90 core tests
passed. The core runner skipped the existing Fedora trackpad test because
its external capture is required. The host init test initially compiled
a production-only module and was corrected by matching the module to the
init runtime's existing test configuration boundary.

The first pager guest run exposed exhaustion of the native stack by a
4 KiB local read buffer. The final pager uses process storage. An earlier
zero-space retry entered recovery before the audit check. The padded
snapshot still required ext4 journal recovery. The final driver conditions
the cleanly shut down volume and checks the same audit cursor after shutdown.

The candidate EFI kernel's SHA-256 is
`2e6f4818eb5f9c5df2d7a95427e8f24d286571fb104bf59760552197aab6f9c9`.
[SHA256SUMS](SHA256SUMS) identifies the installed image, enrolled fixture,
native image, captures and results.

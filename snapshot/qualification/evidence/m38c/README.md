# M38c qualification evidence

## Host build

The host was an AMD Ryzen AI 9 HX PRO 370 with 24 logical CPUs and 86 GiB
of RAM, running Fedora 45 Linux 7.3.4-300.fc45. All builds used clang and
LLD 23.1.5, Rust 1.99.0 and the pinned mtools and Limine inputs. The
comparison started from separate fresh Git archives on the same tmpfs.
The clean case had no local payload outputs or Cargo target. The procedure
ran the normal production builder serially. Other qualification jobs were
active during the retirement build series, which can affect clean timing.

The first profile showed 32 seconds of repeated payload work out of
roughly 40 seconds of rebuild time. The target set from that baseline was
at least 70% off both rebuilds. The matched profile uses a functional
edit within one C payload by changing the argument separator in `echo`.
The stages below are elapsed seconds. Payload time includes generation,
dependency checks and ELF validation. The packaging column includes
preflight. There is one sample per build case.

| Case | M38b payload | M38b kernel | M38b package | M38b total | M38c payload | M38c kernel | M38c package | M38c total |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Clean | 33.86 | 11.94 | 1.02 | 46.82 | 35.32 | 18.37 | 1.19 | 54.88 |
| No change | 31.73 | 6.85 | 1.05 | 39.63 | 0.31 | 0.03 | 1.03 | 1.37 |
| One payload | 31.74 | 7.04 | 1.05 | 39.83 | 0.26 | 0.02 | 0.93 | 1.22 |

No-change elapsed time fell by 96.6%. The one-payload rebuild fell by
96.9% and ran one clang compilation and one LLD link. Cargo returned a
cached kernel. With only the caching change applied, the corresponding
timings were 46.89, 1.23 and 8.63 seconds. A clean-only repeat ran in fresh
archives with the workspace's other qualification jobs stopped. The
reference took 47.23 s (34.09 s payloads, 12.15 s kernel, 0.99 s packaging).
The candidate took 46.65 s (34.02 s payloads, 11.72 s kernel, 0.91 s
packaging). Each time represents one build. The first trial used a
checkout nested in the workspace and inherited the parent Cargo linker
configuration. Its kernel failed to boot. The comparison and guest
evidence use the independent source directories described above.

[Raw stage timings and subprocess counts](build-profile.json) ·
[Isolated clean repeat](build-clean-repeat.json) · [Profile harness](profile.py)

To reproduce, extract `git archive COMMIT` into a new directory outside
other Cargo workspaces. For each commit run
`python3 qualification/evidence/m38c/profile.py ABSOLUTE_SOURCE ABSOLUTE_IMAGE`.
The harness saves the clean and edited images and restores the temporary
`echo.c` change on exit. Append `--clean-only` to repeat just the clean build.

## Production boot and configuration

The reference image comes from accepted M38b `bf4a90b4`. The timed M38c
image comes from `965ccb18`. Both were assembled as normal installed
disks from the respective release archives. The archive supplied each
system tree. Both disks used byte-identical enrolled ext4 data from a
Bitblast-created fixture, with SHA-256
`addc5bca5e50dc037795a1195518b1bfe3d8fa59bc30c1d4307ddc54dc653922`.
The historical M30a installer driver did not recognize the current
desktop's pixels on either build, so it was replaced for this comparison
by the archive-based [fixture assembly](install-fixture.py).

The boot command ran with KVM, four vCPUs, 1 GiB RAM and QEMU 11.1.3.
All ten attempts reached the graphical sign-in marker. The reference
median was 9,589.16 ms. The candidate median was 9,228.05 ms, a measured
decrease of 361.10 ms (3.77%). The firmware and loader medians were
5,734.14 and 5,693.69 ms. The kernel and services medians were 3,855.02
and 3,506.59 ms. The regression threshold was not reached. Host
qualification activity varied during the series, so use the measured
delta as an observation of this run. Synthetic threshold tests exercised
both bounds, a confirmed slowdown, a cleared slowdown and failed boots.

[Summary and image identities](boot-summary.json) ·
[Per-boot timing and QEMU commands](boot-runs.json) ·
[Serial and stderr archives](boot-serial.tar.gz)

The stripped EFI kernel fell from 30,539,768 to 11,522,400 bytes. An
offline readback located all of the packaged `echo` ELF within the
reference kernel and verified its absence from the candidate kernel.
Both kernels carried the Greeter trust reference.
[EFI kernel inspection](kernel-image.json)

The `c6a81125` production, edited-source and edited-configuration builds
booted in KVM. Each verified splash glyphs and release `0.38.3` through
`fetch` and `/sys/summary`, then ran native commands in Alice's Terminal.
The edited image printed `first M38C second` and the config-only image
returned the added `/etc/shell.jsonc` marker with the stock echo output.
The guests wrote and read a new scratch file in `/tmp` and shut down
cleanly. Removing the data partition selected the installed console
recovery shell. That shell ran `/bin/echo` from ext4, read `/tmp` and
observed the existing access denial for a write under `/etc`.
[Installed witness](witness-main/) · [Edited-source witness](witness-edited/) ·
[Edited-configuration witness](witness-config/) · [Recovery](recovery.json)

M23's non-graphical assertions observed an accessory ext4 filesystem
through native reads on the GPT fixture. The selected-attachment test
also held an unrelated disk until init publication, while the selected
device completed and the same namespace assertions passed.
[Native ext4](m23-read.log.gz) · [Selected-disk wait](m23-independent-activation.log.gz)

One-vCPU M14 ran its console workflow from the GPT fixture, including
i8042 input, the ACPI PM clock with HPET absent, scratch writes, explicit
command launch and shell respawn. M25a ran six selector rejection cases.
All failed before publishing init and left the root image region unchanged.
[M14 result](m14-ps2.json) · [Serial](m14-ps2.log.gz) ·
[M25a root selection](m25-root-selector.log)

The 128 MiB fixture did not reach the kernel entry marker on this host.
Limine reported a high-memory allocator failure in the candidate. The
exact accepted M38b qualification image also stopped after the firmware
started its boot loader. The candidate also failed to reach kernel entry
with software acceleration and with firmware VGA disabled. The 128 MiB
qualification case remains unverified.
[Candidate screenshot](loader-128.png) · [Candidate KVM command and result](foundation-128.json) ·
[Accepted M38b serial](m38b-128.log.gz)

The full 512 MiB foundation suite passed on one, two and four vCPUs at
`b2cf2a5c`. It covered scheduler isolation and fault survival, native ELF
loading, VFS mount and cancellation cases, IPC and handle cleanup, and VM
and allocator failures. Two- and four-vCPU host execution overlapped by
2.002 and 2.093 times wall time at their measured peaks. Before the final
run, the process qualification observer exhausted its deadline on one
vCPU. Parking it between checks let the process and disk worker make
progress with the same assertions and deadline. The focused M12a
regression also passed in 38.3 seconds.
[Foundation results](foundation-512.json) · [One-vCPU serial](foundation-cpu1.log.gz) ·
[Two-vCPU serial](foundation-cpu2.log.gz) · [Four-vCPU serial](foundation-cpu4.log.gz) ·
[M12a result](m12a-cpu1.json) · [M12a serial](m12a-cpu1.log.gz)

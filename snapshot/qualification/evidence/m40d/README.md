# M40d implementation evidence

The reference is the installed M40c image from its final review. Its measured
source is `9700798c6475600f06f62082486c471fd2c7d1f9`. The accepted tag
`a92bf12edecf8dfb30b951181bacd4f5da2311ff` adds the review report and evidence.
The M40d candidate image source is `0cb580cebd2114508a84c8077dbd4b0ba5a8ba30`.
Both timing disks carry identical enrolled data with SHA-256
`addc5bca5e50dc037795a1195518b1bfe3d8fa59bc30c1d4307ddc54dc653922`.

## Reproduction

```sh
python3 tools/ponderosa.py build --system --system-image build/m40d-system.img
just qualify-m40d build/m40d-system.img build/m40a-vm004-boot-candidate/boot.img \
    build/m40d-guest --accel kvm
python3 tools/qualify_m39c_transfers.py build/m40d-system.img \
    build/m40a-vm004-boot-candidate/boot.img build/m40d-files --workflow files --accel kvm
python3 tools/ponderosa.py qualify --single --cpus 4 --ram 512
just test-file-manager test-window-policy
just fmt
just lint
```

The installed driver provisions a disposable second ext4 volume. It uses QEMU
keyboard and mouse reports to operate the guest desktop. Guest shell probes
write the path, byte and quarantine witnesses. The desktop checks read guest
scanout. The filesystem ABI qualification includes sampling a generation
before a mutation, observing the change, canceling one open, and querying an
independent open.

The first 128 MiB qualification fixture stalled before kernel entry. A 512 MiB
run reached the filesystem tests and exposed an outdated assertion about the
size of the already-supported fs_open version 4 descriptor. The corrected
512 MiB qualification passed, including the Rust watch payload.

## Boot comparison

Five interleaved KVM boots per image reached graphical sign-in. QEMU 11.1.3
used four vCPUs, 1 GiB RAM, the same OVMF firmware and fresh disk snapshots.
The total median decreased by 45.22 ms (0.48%), within the qualification
threshold. Candidate attempt 3 panicked after kernel entry and before
sign-in in the monotonic clock path with `Invalid`. The retry reached
sign-in. The log is retained with the timings. The clock code is identical
to the predecessor's, and the trigger remains undetermined.
[M40d acceptance blocker BOOT-004](../../debt/BOOT-004.md)

| Median, milliseconds | Accepted M40c | M40d candidate |
| --- | ---: | ---: |
| Firmware and loader | 5695.10 | 5682.69 |
| Kernel and services | 3727.25 | 3692.86 |
| vCPU start through sign-in | 9422.91 | 9377.69 |

[Configuration, checksums and medians](boot-summary.json) ·
[Individual boot attempts and serial logs](boot-runs.tar.gz)

## Installed guest results

The installed KVM demonstration passed on the final runtime image. It exercised
same-window and cross-window drops, volume defaults, Ctrl-copy, Shift-move,
Escape and dialog cancellation, collision protection with different source and
destination bytes, denied cross-volume Move and source retention, and quarantine
on the moved file. It checked automatic refresh after shell create, rename,
move and removal, navigation away from a directory, refresh after metadata
rights were revoked, and release of the secondary mount watch before unmount.
The background menu offered New Folder in empty space and exposed Paste for an
available cut item across repeated openings. Confirmed Paste moved that item
and refreshed both views. The existing desktop shortcut gesture still created
a native symlink. [Guest results](installed-result.txt) · [Shell witnesses](guest-witnesses.txt) · [Serial log](installed-serial.log.gz)

The image's packaged version file matched the source. The splash pixels
matched **Milestone 40d** and build date **2026.12.06**. Both `fetch`
and `/sys/summary` reported kernel release **0.40.4**.
[Splash](version.png) · [fetch](fetch.txt) · [System summary](sys-summary.json)

# M30a design: Graphical `bitblast` installation

**Approved for M30a implementation.** On 2026-11-23, the founder approved the
graphical installer workflow and the storage and boot design. Milestone
acceptance remains subject to implementation and qualification.

M30a uses the same release image and native graphical `bitblast` application
on both platforms. The founder approved booting the QEMU installer image as
virtio-blk alongside a separate virtio-blk target. The ThinkPad boots the
release from USB and installs to internal NVMe. Both platforms support fresh
installation and replacement of an existing system while retaining its data.
[Milestone and acceptance criteria](../milestones/30/30a.md)

## Operator workflow

1. **Select the boot disk and edit a proposed partition layout.** Show the
   model, serial, capacity and transport location where available, alongside
   GPT and partition identities and boundaries. Use the same workflow for a
   blank disk and a disk prepared as one ext4 partition in M29a. Stage GPT
   changes in memory. Let the operator create multiple partitions and assign
   their roles individually. Preserve each retained partition's complete GPT
   entry, including its slot, PARTUUID and both LBA boundaries. Offer unused
   space or explicit deletion and replacement for new partitions. Moving or
   resizing a live filesystem is outside M30a. For the M29a single-ext4
   layout, show the original partition and its entire filesystem as lost if
   the operator selects replacement.
2. **Assign system and data roles.** Put the EFI System Partition (ESP) and
   ext4 root on the boot disk. Let the operator place `/data` in a separate
   partition on that disk or on a selected partition of a second disk. For
   same-disk installation, a second disk can be reserved for a later manual
   mount under `/mnt`. The installer leaves that disk's table and contents
   intact.
3. **Review and confirm.** Show the exact disks and partitions involved, the
   proposed table changes, the resulting mounts, and which partitions or
   files will be overwritten. Require explicit confirmation before the first
   write. Exclude every disk backing the running installer, including its
   unmounted ESP, from destructive selection. If a target is busy or its
   state differs from the confirmed plan, stop and show the current layout
   and any stages already completed. Enable confirmation only after the
   proposed layout passes the capacity checks below.
4. **Install and verify.** Keep the window responsive during I/O. Show the
   current stage, its target, and transfer progress when measurable. Report
   failures with the affected target and completed stages. Show success after
   flushing, reading back and checking the boot configuration. Prompt the
   operator to detach the installer medium and boot the selected target.

## Bitblast interface revision

The installer opens with separate system and data disk selectors. Suggested
layout sizes and the custom partition editor are available from the same
screen. The custom editor shows a disk map and partition table with explicit
size, partition type and mount role. Partition controls edit the proposal in
memory. Size inputs accept a number with a unit selector or a suffix such as
`64 GB` or `1.5 GiB`. Decimal units and binary units preserve their usual
meanings. The preview shows the sector-rounded result.

Review and confirmation occupy separate screens. Both display the proposed
changes. The confirmation step keeps the compatibility warning for
keep-data replacement. The progress screen reports the active stage and
offers to stop at a verified stage boundary.

The installed archive is assembled before staging Bitblast or its release
artifacts. The live image exposes the application in Menu. The compositor
omits the Menu entry when the executable is absent. QEMU still runs this same
live image over virtio-blk.

The layout draws on the disk selection and unallocated-space rows in Windows
Setup, the manual partitioning flow in Ubuntu and the explicit storage editing
and review steps in Anaconda.
[Microsoft Windows Setup](https://learn.microsoft.com/windows-hardware/manufacture/desktop/windows-setup-installing-using-the-mbr-or-gpt-partition-style) ·
[Ubuntu Desktop installer](https://ubuntu.com/desktop/docs/en/24.04/tutorial/install-ubuntu-desktop/#disk-setup) ·
[Fedora Anaconda partitioning](https://fedoraproject.org/wiki/Changes/Anaconda_Web_UI_Partitioning)

## Storage and boot design

- **GPT and ext4.** Use the M29d disk metadata, GPT bounds and complete-table
  commit ioctls. The kernel retains per-disk admission, stale-state and
  mounted-volume checks, write ordering and verified publication. Open the
  resulting partition handles after publication. Use native ext4 formatting
  for a fresh data volume. Fresh installation can overwrite only the
  partitions identified in the confirmed plan. Without a verified GPT,
  unused space cannot be established. Even on a blank disk, select
  **Replace partitions** explicitly to initialize GPT. Review discloses
  replacement of the entire map and loss of access to any prior partitions,
  including those beyond the proposed writes.
- **Capacity before confirmation.** Validate every selected disk together,
  including during reinstall, before submitting any GPT or format request.
  Check sector size, GPT bounds, alignment and non-overlap. For each ext4
  format, use the native formatter's layout calculation in a read-only
  preflight on the proposed span. Compare available blocks and inodes after
  metadata and journal overhead with the expanded root tree or fresh data
  inventory, accounting for per-file block rounding, directories and links.
  Require the ESP span to hold the complete prepared FAT32 image. Show
  required and available capacity by role, distinguishing partition size
  from usable filesystem capacity, including when the ESP image occupies
  only part of its partition. Identify the limiting role or resource when
  a plan fails. Retained data requires identity and geometry checks only.
- **Release archive.** Package the clean production root tree as
  `gultall.install`, an archive readable as an ordinary file on the USB
  installer's read-only root. Build the archive before assembling the live
  root and size the live filesystem to hold it. Ship the matching kernel and
  Limine EFI executable with the same release. The archive contains the
  installed directories, regular files, modes and symlink targets, including
  the empty `/data` mount point. The live session's files and mounted data
  are outside the archive.
- **Root installation.** Review computes the archive inventory from private,
  digest-verified copies. At confirmation Bitblast reads the release again and
  hashes the bytes it copies into private memory against the reviewed
  manifest. The worker owns those copies through extraction, transfer and
  readback. A changed digest, failed read, cancellation or failed allocation
  while preparing the copies stops before target reservation. This uses
  resident memory proportional to the three packaged artifacts and a bounded
  transfer buffer. On fresh install and
  reinstall, format the confirmed root partition with native ext4 at its
  selected size. Mount it for installation and extract with a bounded buffer.
  Resolve entry paths beneath the target root, reject absolute entry names
  and parent traversal, and never follow symlinks while extracting. Recreate
  symlink targets verbatim, including `/home` pointing to `/data/home`.
  Flush and verify file contents, modes and link targets against the release
  before writing the ESP.
- **Fresh data installation.** After native ext4 format, mount the confirmed
  data partition privately under its reservation. Populate it from the same
  directory inventory used to build the release data volume. Relative to its
  root, create `home/root/etc`, `local/bin`, `local/launcher`, `etc/init`,
  `state`, `cache`, `log` and their parents with the packaged modes. Include
  the conventional `lost+found` supplied on the release volume. Flush and
  detach, reopen the selected volume and verify the directories and modes
  before the ESP update. In keep-data mode skip this entire stage.
- **EFI payload.** The proposed prepared FAT32 ESP image uses a bounded
  installer buffer and a partition-scoped transfer interface for the offline
  target. The interface must check rights, bounds, target role,
  current identity and revision, and exclude conflicting mounts and storage
  mutations for the duration of the transfer. Flush and read back the
  completed ESP image. This adds no general-purpose FAT filesystem to the kernel.
  Update the syscall reference and both SDKs if the interface changes the ABI.
- **ThinkPad storage startup.** The USB installer and the installed system
  share the board-specific PCI and VT-d takeover. Quiesce firmware DMA and
  establish the device domains before enabling the storage controllers.
  Activate NVMe independently of USB storage discovery, including when the
  USB port is empty. Complete discovery of eligible devices before resolving
  the root volume. Preserve the existing USB and QEMU virtio-blk boot paths.
- **Boot selection.** Retain the UEFI and Limine handoff. For a ThinkPad
  installation, write `system-disk=nvme` to restrict root selection to
  internal NVMe. Identify root by its disk GUID and PARTUUID. Resolve
  same-disk data by its PARTUUID on the selected root disk, and split-disk
  data by the second disk's GUID and the data PARTUUID. Require a unique
  match before mounting or performing filesystem recovery on each volume.
  Review rejects split targets on different transports, equal known disk
  GUIDs, and equal known root/data PARTUUIDs. The boot settings writer
  repeats these checks using the identities read after GPT publication.
  A missing or ambiguous root stops boot with a local diagnostic. With a
  unique root and missing or ambiguous data, identify the expected volume
  on the console and start the existing recovery shell. Leave all candidate
  data volumes untouched.
- **Installed ESP.** Generate the Limine settings from the committed GPT.
  After verifying root and any fresh data volume, write the ESP and read back
  the boot files and selectors. Check them against the selected partitions.

[M29d block ioctl contract](SYSCALLS.md#native-block-device-ioctls-37-m29d) ·
[Production boot layout](fs_layout.md#volumes-and-boot) ·
[ThinkPad storage evidence](THINKPAD-HARDWARE.md#m29a-m30-and-m61-nvme-and-installation)

### Binding storage operations to confirmation

Keep the disk handles used for review. Record each disk's revision, geometry,
current GPT (or explicitly approved initialization), and complete proposed
GPT if it will change. Bind each role to its slot, type, inclusive LBA range and
existing PARTUUID or request for a new one. Record which roles permit a GPT
change, root format and extraction, fresh data format and population, or
ESP update. A retained data partition carries only its identity and
preservation role.

After confirmation and before the first write, acquire a kernel reservation
on each participating disk, including a split disk holding retained data.
Leave a disk reserved for later use under `/mnt` outside the operation.
Admission uses the existing per-disk gate to check the retained handle,
reviewed revision, on-media layout, boot backing disks and conflicting mounts.
Acquire reservations without waiting for another installer to release one.
If any admission fails, release those already acquired and return to review
with all media untouched.

The reservation is a proposed addition to the block ioctl contract. It pins
the reviewed disk and limits the owner's mutations to the confirmed table
and roles. The per-disk gate guards each operation; the reservation remains
in force between calls. Competing mounts, rescans, GPT writes, formats and
repairs on that disk return busy. Metadata reads and work on unrelated disks
can continue. Give the installer exclusive filesystem access to its temporary
root mount through extraction, flush, readback and detach. Apply the same
exclusion through the final ESP readback. Document the ABI in both SDKs and
the syscall reference.

Only a successful operation on the reservation advances its expected state.
After GPT readback and publication, bind new partition handles to the verified
successor generation. Match every slot to the confirmed table, accepting
generated identities only where requested, including the disk GUID on
initialization. Use those verified identities for boot settings. A successful
format advances the expected disk revision for sibling roles as well. Check
identity, generation and expected layout under the gate at each destructive
stage. An unexpected change or failed operation ends the plan; reopening a
device by name or adopting its latest revision cannot renew confirmation.

Commit and verify every planned GPT before starting any format or payload.
If the second commit fails, identify the first disk's durable change and the
failed disk's last verified state. Require fresh inspection and confirmation
before retrying. On operator cancellation, finish the active stage and its
verification, then release the reservations. On owner exit or reservation
close, reject new work, drain in-flight I/O and detach installer mounts before
making the disk available again. After power loss, start review from the
observed media.

## Replace system, keep existing data

Offer this option alongside full installation when the selected Gultall
installation's boot configuration identifies a unique, suitable data
partition. Support both data placements. Before confirmation, show the system
partition to overwrite, the Gultall EFI files to update, and the retained data
partition. Display the required warning verbatim:

> This build may be incompatible with your existing data. If you continue, you are responsible for the resulting system.

Let the operator proceed after the warning. Reinstall keeps the existing GPT
and writes only the approved root partition and Gultall's dedicated ESP. Leave
the data partition unmounted by the installer and preserve its identity,
boundaries and contents. Point the replacement boot configuration at that
same partition. Shared ESP and GRUB integration belong to M30b. Compatibility
assessment and data migration are deferred by the milestone.

## Cancellation and interruption

Cancellation before the first write leaves the installation intact. During an
active write stage, show that cancellation is pending and stop at the next
stage boundary. Each completed stage includes its required verification.

| Stage | If I/O fails or power is lost |
| --- | --- |
| GPT commit, fresh install only | Use the existing GPT write ordering and readback. One table copy may have changed. Stop before formatting or copying and inspect the table before retrying. |
| Fresh data format, population or verification | The selected data volume may be incomplete. Report the failed step, stop before updating the ESP, and obtain confirmation for fresh data initialization before repeating the stage. |
| Root format, archive extraction or verification | The target root may be incomplete and unbootable. Stop before writing the ESP. Recover from USB, revalidate the target and restart root installation from the archive. The retained data partition receives no writes in reinstall mode. |
| ESP write or verification | The target may be unbootable even if the installed root verified. Recover from USB and revalidate root and data before rewriting the ESP. |

## Qualification and open gates

- **Layout preflight.** Start with an M29a single-ext4 disk containing a
  known file. Attempt to shorten it while retaining the filesystem. Verify
  refusal and byte-identical media. Stage a destructive replacement and try
  an ESP one sector short of its image, a root too small for the expanded
  tree, and a split fresh-data span below the formatter minimum. For each,
  verify the UI identifies the failing role and both disks remain unchanged.
  Correct the sizes, explicitly confirm loss of the original filesystem and
  complete installation from the same starting layout.
- **Fresh data contents.** Compare the installed directories and modes with
  the release inventory. From the installed shell, run `cd ~`, write a file,
  reboot, and read it through `/data/home/root`. Inject a data-population
  failure on disposable media and verify the ESP receives no writes. For
  keep-data reinstall, omit one seed directory on the existing data volume
  and verify a byte-identical partition before first boot.
- **Confirmation and concurrency.** On disposable media, complete a same-disk
  install through GPT publication and both formats under one confirmation.
  Rescan between review and admission and verify stale rejection before any
  installer write. During extraction and ESP readback, attempt a competing
  mount or rescan and observe busy while an unrelated disk remains usable.
  Target the installer's own ESP and verify rejection and unchanged contents.
  Terminate the installer during transfer, then verify that a fresh operation
  can acquire the disk after cleanup. Fail the second disk's GPT commit and
  check the UI identifies both disk outcomes and no format or payload began.
- **QEMU.** Boot the installer as virtio-blk with a separate blank, disposable
  virtio-blk target.
  Install through the guest UI, detach the installer, boot to the desktop,
  and verify the installed root and writable `/data`.
- **Archive and root capacity.** Install onto a disposable 1 GiB root.
  Compare installed files, executable modes and symlink targets with the
  release. Verify that a file present only in the live USB root is absent.
  Check installed root capacity with `df /`, run `remount-root`, and write
  and read back a file larger than 64 MiB. With a truncated archive, verify
  that the installer reports the source error before changing the target.
- **ThinkPad.** Record and obtain authorization for the physical target disks
  and partitions before any writes. Install from USB onto the designated
  NVMe layout, power off, and physically remove the USB stick. Cold-boot
  from internal NVMe to the desktop. Verify the backing GPT identities for
  `/` and `/data`, write a file on `/data`, and read it after a second
  USB-free cold boot.
- **Boot selection failures.** On disposable media, present two eligible
  clones with identical root disk and partition GUIDs. Boot with each
  discovery order and verify the same ambiguity diagnostic and byte-for-byte
  preservation of both candidates. With a unique root, repeat for cloned
  split-data disks and for an absent data disk. Verify the console recovery
  shell identifies the expected data volume and both clones retain their
  contents in either order.
- **Across both platforms.** Exercise both data placements with two disks
  present. In the same-disk case, check that the reserved disk's table and
  existing file survive, then read the file through `/mnt`. Reinstall a
  distinguishable build in both layouts. Verify pre-write cancellation,
  compare retained partition identity and contents before the first boot,
  and read the original files through `/data` after boot. Verify the M30a
  version through the existing build and splash configuration.
- **Blocking debt.** Exercise held-key repeat and release in Editor and
  Terminal on QEMU and the ThinkPad, including focus changes. On the installed
  system, verify `dmesg -w` delivers records emitted after it starts. Cover
  ordered delivery, loss reporting, cancellation and idle waiting.

[DESKTOP-004](../qualification/debt/DESKTOP-004.md) ·
[KLOG-003](../qualification/debt/KLOG-003.md)

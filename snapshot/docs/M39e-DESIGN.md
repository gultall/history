# M39e file-backed userspace mappings

**Founder-approved design of record for M39e.** The founder subsequently
directed implementation to begin. The approval covers the mapping and
unmapping subset, backend scope, read authority lifetime, mutation and EOF
behavior, fault outcomes, conditional unmap progress, and Linux-style
first-touch behavior on demand-capable syscall copies. The accepted base is
`milestone_39d` at `4da05274f512c91473632fccd523a5688d9e86ea`.
M39e gives ordinary native processes read-only private mappings of regular files
and ships the pinned Toybox `file` applet on that path.
[Milestone contract](../milestones/39/39e.md)

## Native contract

Use the existing VM region index to choose a free page-aligned address in the
calling process. `mmap` takes an existing VFS handle, a page-aligned byte offset
and a positive byte length. Offset zero and nonzero aligned offsets are valid.
The virtual span is the length rounded up to the platform page size (4 KiB on
the current target). Check offset plus the rounded span, address addition and
the user range before publishing a region. Require kernel-selected placement,
`PROT_READ` and `MAP_PRIVATE`. Reject unknown bits and unsupported placement,
protection and sharing modes. Install user-readable, read-only, NX translations.
Only region metadata and the backing reference are funded at admission. There
is no per-map commitment to fund every future resident page.

The native ABI uses calls 60 and 61 and the existing syscall
convention. The signatures leave room for later protections and share modes.
Each argument is a 64-bit register value. Unused registers carry no inputs.
The result is in RAX, with RCX and R11 clobbered.

| Call | RDI | RSI | RDX | R10 | R8 | R9 | Success |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `mmap` (60) | Address, must be zero | Byte length | Protection, `READ = 1` | Mode, `PRIVATE = 2` | Native VFS handle | File byte offset | Base address |
| `munmap` (61) | Page-aligned user base | Byte length | | | | | Zero |

`munmap` rounds a positive length up to pages and removes file mappings in the
resulting interval. It supports removing a whole mapping, either end or a middle
subrange, and can span multiple file mappings. Holes within a valid user range
are harmless. If the interval intersects any live region of another kind, reject
the whole operation. Keep surviving fragments at their original addresses with
their original file offsets and permissions. The anonymous memory release call
continues to accept only its existing region kinds.

| Error | Condition |
| --- | --- |
| `EBADF` (-9) | Invalid, stale or wrong-type handle. |
| `EACCES` (-13) | Handle lacks READ or current VFS read admission denies access. |
| `EINVAL` (-22) | Zero length, misalignment, invalid user range, unknown flag bits, invalid flag combinations or an unmap overlapping another region kind. |
| `EISDIR` (-21) | Source handle identifies a VFS directory. |
| `EOPNOTSUPP` (-95) | Recognized request outside the supported subset or a backend or VFS object that cannot provide the required inode and mount lifetime or page reads. |
| `EOVERFLOW` (-75) | Size rounding or the file-offset span overflows. |
| `ENOMEM` (-12) | No virtual span fits, or mapping or split metadata cannot be funded. |
| `ECANCELED` (-125) | The operation is canceled before publication or removal. |

Propagate errors from VFS read admission, including ACL I/O failure. Record the
complete error and validation order in the native reference with the final
dispatch. A failed map publishes no address or retained reference. A failed
unmap removes no translations and changes no region metadata.
[Native syscall reference](SYSCALLS.md) · [VM architecture](ARCHITECTURE.md)

## File authority and backend ownership

Resolve names through the existing VFS open call. At mapping admission, pin the
open handle long enough to check its READ right, regular-file type and current
caller authority against the same retained VFS object and home binding used by
ordinary `read`. Before releasing the handle pin, clone its VFS `Location` into
the admitted source. The location keeps the exact mount attachment and inode
alive. All surviving mapping fragments and outstanding fills own references to
that source. The mapping retains the admitted read authority for its lifetime.
Subsequent ACL changes can deny a new mapping or direct read. They leave an
existing mapping, including its later page-ins, usable. Mapping ownership stays
in the caller's address space. The source handle's offset, subsequent closure,
reuse, rename or unlink cannot change the admitted file identity.

On a manually mounted volume the source's `Location` keeps the mount reference
count above the registry and topology baseline. `disk unmount` returns `EBUSY`
while any mapping fragment or outstanding fill pins that attachment, including
after the source handle closes and its name is unlinked. Taking the source from
an already pinned open location keeps this ownership continuous through map
admission. Once the source retires, ordinary unmount can flush the volume, stop
its orphan worker and detach the mount, subject to the existing busy and I/O
checks. Linux records the file object in the file-backed VMA. OpenBSD documents
that mappings survive descriptor close. Gultall's busy-unmount rule follows
its own VFS contract.
[VFS location and busy check](../kernel/src/vfs.rs) · [Disk unmount](../kernel/src/block/admin.rs) · [Accepted mount contract](M29a-IMPLEMENTATION.md) · [Linux VMA fields](https://docs.kernel.org/mm/process_addrs.html#core-fields) · [OpenBSD mmap(2)](https://man.openbsd.org/man2/mmap.2)

Enable ramfs and native ext4 for regular files whose ordinary backend read path
can provide the required semantics. Ramfs retains the file object and reads
under the data lock. Ext4 uses the retained, tracked inode and existing reader
checkpoint so size and content for one page come from the same read. Keep the
unnamed inode and its storage until the last file holder retires. A read-only
mount can participate when its backend supplies the same identity and read
guarantees. Sparse regular files are valid sources. An ext4 file representation
that the native read implementation cannot serve is ineligible.

Virtio-fs initially declines. Its ordinary positioned read opens and releases a
host file handle per request. Participation needs an explicitly retained host
open and a page-read contract for host writes, truncation and disconnects.
Generated reports, devices and streams also decline. Return the refusal during
mapping admission so callers can distinguish it from a subsequent page-in error.

Ordinary mappings read the live file and take no executable lease. Ext4 writes,
append and truncate keep their ordinary behavior subject to any independent M39d
lease. The executable loader still validates and pages from its pinned version,
or uses its existing eager path when a source declines a snapshot. For M45a, a
backend page lookup may source bytes from the ext4 cache. A private fill must
preserve its observed bytes even if the cache entry later changes. The retained
file identity and page-read result stay independent of cache or VM residency.
[M46g](../milestones/46/46g.md) and [M46h](../milestones/46/46h.md) define the
extra coherence and durability contracts for shared writable pages.
[M39d ownership contract](M39d-IMPLEMENTATION.md) · [VFS authorization](../kernel/src/vfs.rs) · [Virtio-fs reads](../kernel/src/fuse.rs)

## Page contents and failure

Admission can succeed for a span that extends beyond EOF, including an empty
file. On first access to a page, obtain the page's file bytes and the read count
from one positioned read ordered with backend writes and truncation. A read of
zero bytes at the page start means EOF. A positive short read supplies the final
file bytes and the remaining bytes in that page are zero. Holes within file size
read as zero. VM protection is page-granular. Bytes between the requested length
and its rounded end belong to the same last mapped page and can contain file
bytes through that page's EOF. The caller's logical byte length remains the
requested length.

Each resident page keeps the bytes from its successful fill until unmap or
exit. Later writes, growth and truncation affect still-unpopulated pages.
Separate pages or mappings can therefore observe different file states. In
particular, a resident page survives shrinking the file below that page while
first access to a page now wholly beyond EOF faults. An initial zero-filled tail
stays zero even if the file later grows. This policy allows normal edits without
cross-address-space invalidation and suits consumers that can tolerate a changing
file. A consumer needing a coherent whole-file view must arrange stable input.

For a permitted user read of an absent page, successful page-in installs the
private frame. EOF at page start and failed storage reads produce the existing
vector 14 fault completion with the faulting address handled through the normal
diagnostic path. Distinguish EOF from I/O in kernel diagnostics. Frame or table
exhaustion uses the existing demand-exhaustion completion. A write or instruction
fetch produces a protection fault and does not initiate file I/O. Cancellation
uses existing task cancellation and retirement rules.

### Syscall buffers

Demand-capable `Space::copy_user` can be the first reader of a file-backed
page. For example, a pipe write can fault in an untouched mapped source and
deliver its bytes without a prior userspace load. Use the same page-content
and identity rules as a user fault. Report inaccessible ranges, EOF and I/O
failure through the call's usual copy-error path. A pipe write reports
`EFAULT` (-14) for those failures and `ENOMEM` (-12) for page or table
exhaustion. A kernel copy failure preserves the caller's process. Pipe writes
stage each transfer before enqueuing it, so a failed copy leaves the queue
unchanged. Other calls retain their copy-error and partial-transfer rules.

`Resident::read` keeps its resident-only behavior for file-data and anonymous
pages. Either copy path can read a resident file-data page. Preserve M39d's
lazy ELF buffer behavior on both paths. File-data mappings remain read-only.
A pipe read with queued bytes returns `EFAULT` for a mapped destination,
including a resident one, before consuming the bytes.

An address space requires the removal fence if it has disk-backed ELF regions
or has published a file-data mapping whose fill can release the VM lock. Publish
that requirement under the VM lock together with the first such region and keep
it enabled for the lifetime of the space. Every affected buffer transaction and
live removal path must check the requirement under the VM lock. If a caller
observes it without the fence, release the VM lock, acquire the fence, and then
reacquire the VM lock before validating buffers or changing translations. This
orders the first mapping admission against copies and removals already in
progress and preserves the fence-before-VM order. It also covers address spaces
that have no disk-backed executable. Paths that retire a live mapping, reclaim a
stack, or revoke access must participate in the same fence protocol.

For a demand-capable fill, retain the fence, drop the VM lock before waiting for
fill admission or backing I/O, and reacquire it before publishing a translation
or continuing the copy. The fence keeps earlier validated pages stable while
the lock is released. Recheck the current file-data identity, access and leaf
under the VM lock before using the fill or returning its error. Document which
native callers admit pageable input and which use resident-only buffers. Audit
demand-capable callers for locks that the pager or its backend can acquire.
Stage input before entering a pipe or filesystem critical section that would
conflict with a fill.
[Linux pipe write path](https://github.com/torvalds/linux/blob/master/fs/pipe.c) · [VM copy paths](../kernel/src/memory.rs) · [Pipe transfer](../kernel/src/streams.rs) · [M39d ELF copy contract](M39d-IMPLEMENTATION.md#faults-and-retirement)

## SMP publication, removal and teardown

Use the existing page-table update machinery and share M39d's per-address-space
disk-fill admission between blocking data fills and disk-backed ELF fills.
Coalesce simultaneous fills in the same space and leave other spaces independent.
Acquire fill admission without holding the VM lock. While holding the VM lock,
validate the read against the region and acquire an independent reference to the
admitted source, including its inode and mount pin. Capture a stable mapping
identity, virtual page and corresponding file offset. Release the VM lock before
backend reads and private frame funding.
Publish a zero-initialized frame only after reacquiring the VM lock and verifying
that the same mapping still covers the page with the same file offset and read
access. A surviving fragment keeps the mapping identity. A replacement mapping
must have a different identity even if it uses the same address and file offset.
Recheck the identity before applying either a successful fill or an EOF, I/O or
allocation failure. On mismatch, discard the old result, release its source and
fill admission, and retry the access against the current region or translation.
A replacement mapping can supply bytes to the same faulting load. A removed
address with no permitted replacement takes the ordinary invalid-access path.
Task cancellation still follows its existing policy. If a sibling has already
published a valid leaf, reuse it and return the spare frame. Roll back partially
installed page tables on failure. Keep filesystem I/O and retirement outside
the VM lock, and hold no spinlock through an operation that can sleep.

Plan unmap and fund any split metadata before changing the region index or PTEs.
Revalidate the plan if metadata preparation released the VM lock. In a space
that requires the removal fence, acquire it before the VM lock for removal.
An admitted syscall copy can hold the fence while filling a data or ELF page
or while waiting for shared fill admission behind another fill. `munmap` may
wait on the copy through the fence. A hardware data fault acquires fill
admission independently of the fence. Once `munmap` has the required fence and
VM lock, it can detach the range while a hardware fill is outstanding, without
acquiring fill admission or joining the fill.

Use acknowledged TLB invalidation before reusing detached frames or page-table
storage. The fill keeps the source pinned through publication or discard,
including error and cancellation cleanup. A removed mapping no longer admits
publication. Whole-region removal and process cleanup can proceed with zero
free frames. Quiescent address-space teardown releases surviving region
references and page tables and leaves ext4 orphan reclamation to the existing
lifetime machinery. If the volume detaches before its worker reclaims a released
orphan, ext4 recovers it on remount. Capacity derives from address space,
metadata and available memory.
[VM implementation](../kernel/src/memory.rs) · [M39d locking contract](M39d-IMPLEMENTATION.md#faults-and-retirement) · [VM removal and reclamation evidence](../qualification/debt/VM-002.md)

## SDK and installed applet

Add native C and Rust wrappers and a matching `mmap` and `munmap` subset to the
existing POSIX source SDK. Accept its caller-owned open-file state, use byte
offsets and leave its cursor alone. Retain the SDK's negative errno convention.
Rust exposes raw mapped memory with documented safety requirements for bounds,
readability, lifetime and coordination with unmap. Update the living native
reference and both binding layers together. Document first-touch behavior for
demand-capable and resident-only input buffers, and distinguish page-in faults
on userspace access from errors returned by a syscall copy.

Package Toybox 0.8.12 `file` as `/bin/file` and retain the upstream attribution.
Add `payloads/commands/definitions/file.jsonc` and its companion `file.md` in
the established format. Use the definition to generate the parser and embed
the manual for the supported options, operands and failure behavior.

Keep `do_regular_file`'s writable prefix buffer and existing empty-file
handling. Text and common binary formats such as PNG use that prefix. The
validated ELF branch maps the file to inspect program and section headers.
Adapt that call site to request `PROT_READ` and `MAP_PRIVATE` at file offset
zero. Check the signed SDK result for every negative value before converting
a successful address to a pointer. On admission failure, report the operand
and mapping error on stderr, finish that operand without a table-derived
classification, and continue with any remaining operands. The command returns
status 1 if a mapping failed.
Unmap only after a successful mapping, including when ELF parsing ends early.
Deferred read failures follow the process fault contract.
[POSIX SDK](POSIX.md) · [Toybox source pin](../vendor/toybox/README.md) · [Pinned ELF parser and prefix classifier](https://github.com/landley/toybox/blob/0.8.12/toys/posix/file.c#L30-L201) · [Pinned error handling](https://github.com/landley/toybox/blob/0.8.12/lib/lib.c#L7-L40) · [PAYLOAD-001](../qualification/debt/PAYLOAD-001.md)

## Qualification plan

- Boot an installed production image as an ordinary user. Use a valid ELF
  fixture whose section header table starts beyond the initial prefix, on a
  page that earlier ELF parsing does not touch. Include an `SHT_SYMTAB` entry
  on that page so reading it determines the `not stripped` result. Match the
  pinned host applet's output. In the instrumented guest run, correlate the
  successful data mapping in the `/bin/file` process with a first read fault
  and successful page-in at the page-aligned file offset of the table. Record
  the file identity, mapping base and fault address to distinguish this page-in
  from executable paging of `/bin/file` itself. Verify mapping cleanup.
- Force admission failure on the same ELF after the prefix read. One production
  path is a readable copy on a virtio-fs export, where mapping returns
  `EOPNOTSUPP`. Verify the operand and mapping diagnostic, normal process exit
  with status 1, and continued classification of a following valid operand.
  Verify there is no access through the failed result, no `munmap` for that
  operand and no table-derived stripped status.
- Keep valid text, common non-ELF binary and spaced-path fixtures for output
  parity. Compare the classifications and exit results with the same pinned
  applet on a POSIX host. Check the embedded manual through `man file`.
- Run native C and Rust probes on ramfs and ext4. Exercise nonzero offset, handle
  close and reuse, name replacement and unlink, sparse ranges, partial EOF and
  fully out-of-file pages, denied read authority, write and execute faults, and
  backend refusal. Order writes, truncate and growth with touches on both sides
  of the operation. Test permission changes on an admitted mapping and a fresh
  admission against the same retained source.
- Use a native process without a disk-backed ELF image to exercise the copy
  policy on a fresh ext4 data mapping. Write a small payload from one untouched
  mapped page to an empty pipe. Require the full payload count and trace the
  page-in during that syscall. Attempt to read those queued bytes into the same
  now-resident mapping and require `EFAULT`. Read into a resident writable
  buffer and compare the exact count and bytes. In separate untouched-input
  runs, exercise EOF, injected I/O failure and injected allocation exhaustion.
  Require `EFAULT`, `EFAULT` and `ENOMEM` respectively, and confirm that the
  process survives and the pipe is empty after closing the write end. Exercise
  `Resident::read` on untouched and resident mapped input, requiring a copy
  error without a fill and an exact copy after a user load, respectively.
- With no disk-backed ELF image, use a pipe payload that crosses a page
  boundary within one transfer. Pause the copy after it stages bytes from the
  resident first page and releases the VM lock to fill the next mapped page.
  Attempt to unmap the first page and observe removal awaiting
  the copy's fence. Release the fill, check both pages' exact bytes in the
  completed transfer, and verify that unmap can then detach the first page.
  Include a focused first-admission race that starts a copy or live removal
  before fence activation and verifies that it either finishes under the VM
  lock before admission or takes the fence before proceeding.
- Use the existing secondary ext4 mount fixture and its `disk unmount` entry
  point. Map a file with distinct contents on two pages, unlink it and close its
  handle. Keep every working directory outside the mount and release other pins,
  including directory handles. With both pages untouched, require `EBUSY` from
  unmount, then verify first touch reads the original bytes. Pause a sibling's
  first touch of the second page after it takes its source reference and before
  it enters filesystem I/O. Remove the last mapping and require `EBUSY` again
  while the fill is paused. Resume the fill and observe its stale result being
  discarded and its source reference retiring. Require unmount and remount to
  succeed afterward. Verify the original inode and its blocks were reclaimed
  after remount, with no reuse between the checks.
  [Existing secondary mount qualification](../tools/qualify_m29a.py)
- Exercise the three-thread wait on SMP in a process with a disk-backed ELF.
  Pause a data fill after it owns shared fill admission and has released the
  VM lock, before it enters filesystem I/O. Start a resident syscall copy
  that owns the removal fence and needs an absent ELF page. Observe it waiting
  for fill admission. Start `munmap` for the data mapping and observe it waiting
  for the fence. Release the data fill. Keep the ELF copy's fence held until
  the data reader records its loaded bytes in a resident witness, so unmap
  cannot race the restarted load in this run. Require the trace to show
  data-fill admission release, completion of the ELF copy transaction and
  release of its fence, then unmap detachment. Record the thread returns
  separately from the kernel events, since scheduling can change the order in
  which userspace observes them. Verify all three operations complete.
- In separate same-address remap runs, pause the old data fill after it retains
  its source. With the removal fence available, unmap and place a replacement
  file mapping at the same virtual address using kernel-selected placement in
  a controlled layout. Assert address reuse and use distinct old and new bytes.
  Release the old fill once with a successful read and once with injected
  `EIO`. Require the faulting load in each run to retry against the replacement,
  read its exact bytes, and continue executing. Check that the old result never
  publishes a translation or causes a process fault and that its pin retires.
- Exercise subrange removal, failed split preparation, and page read or frame
  or table allocation failure on a mapping that remains current. Verify
  process-local completion, unrelated progress, and expected frame and inode
  reclamation after unmap or exit. Include a focused M39d regression for
  executable faults, write exclusion and eager virtio-fs launch, plus existing
  VM removal and syscall copy checks.
- Before handoff, run the configured format and Clippy checks and a full system
  build. Check the splash for **Milestone 39e** and `/sys/summary` and `fetch`
  for **0.39.5**. Compare installed boot times with accepted M39d under the
  same configuration and retain both medians and per-boot evidence. M39e's
  demonstration has no designated physical-hardware requirement.
  [Boot-time qualification](BUILD-QUALIFICATION.md#boot-time-comparison)

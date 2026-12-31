# M46h general writable shared mappings

The founder approved mapping past EOF, including empty files. Mapping reserves
addresses without extending the file. As in M39e, a whole page without backing
produces the vector 14 file-mapping-eof completion on user access. Kernel
copies keep their existing copy errors. Unlike a private snapshot, a shared
translation must follow size changes. The final partial page can be accessed
but its padding never extends the file. Growth must erase padding before
exposing new bytes, including gaps before positional writes.

## Backend and lifetime

FilePages retains the authorized location, pins writable admission against
execution, obtains a shared VFS frame or EOF and submits range sync. Only
native writable extent-based ext4 opts in. Other backends decline with
EOPNOTSUPP because private read support alone cannot ensure coherence.
Keep existing handle, ACL, W^X, protection and range overflow checks.

The volume checkpoint writer orders page lookup, append position, descriptor
writes, allocation, truncate, eviction and journal capture. Before shrinking,
revoke from the new boundary page onward. Before extending, revoke the old
partial page. Use the process registry to pin one address space at a time
and try its resident fence and VM lock in removal order. Detach matching
frame identities through the ordinary acknowledged shootdown path. A scan
alone cannot prove quiescence. Check for exclusive cache ownership under
the writer, including outstanding fills and retiring processes. If busy,
release the writer and retry from current size and append position. Never
wait on a resident copy under the writer since it may need the checkpoint.
No fresh fill can start against that cache entry between proof and mutation.
Unmap, protection changes and exit retain their existing lock and pin rules.

Only after publication trim discarded pages and zero the boundary tail.
Keep surviving dirty bytes even on a full filesystem. A failed precommit
can cost a refault but preserves the old bytes and size.

## Pressure and durability

Charge each potentially writable cache frame regardless of dirty bits.
At the volume budget, revoke, drain pending writes and synchronously publish
a victim before allocating. Skip busy victims. Failed publication retains
retryable bytes. Do not allocate an unbounded overflow cache.

Keep M46g's conservative snapshots. Successful MS_SYNC covers prior stores
in intersecting pages and fsync drains the volume. Racing stores may require
another sync. Live pins keep pages eligible even after a successful capture.
Unmap and exit release pins without promising durability. Safe unmount and
power drains report pending errors. Indeterminate media failure fences the
volume. A replacement device cannot inherit pins. Restart replays committed
JBD2 images and resumes persistent shrink cleanup.

## Qualification

Use the installed SMP guest, hosted C and both SDKs. Exercise simultaneous
mapped and ordinary I/O, growth from empty, append, partial unmap, live
shrink and EOF fault, regrowth, eviction and refault. Retain the M46g
snapshot race, reboot, full-volume, unmount and injected error checks.

## Comparison with other systems

[Linux mmap](https://man7.org/linux/man-pages/man2/mmap.2.html) permits
a larger mapping and delivers SIGBUS on whole pages past EOF. Its manual
warns about lingering stores in the partial page. The
[Linux truncate path](https://github.com/torvalds/linux/blob/master/mm/truncate.c)
coordinates page cache removal and unmapping. Gultall explicitly clears
padding on growth so those stores cannot turn into newly valid file data.

[FreeBSD](https://man.freebsd.org/cgi/man.cgi?query=mmap&sektion=2) documents
SIGBUS on accessing whole pages lost to truncate.
[NetBSD](https://man.netbsd.org/mmap.2) also specifies SIGBUS past the last
page. [OpenBSD](https://man.openbsd.org/mmap.2) notes that some architectures
deliver SIGSEGV. The Gultall hosted wait interface reports vector 14 as
SIGSEGV and retains the more specific EOF reason in the kernel fault log.

[Apple's file mapping guidance](https://developer.apple.com/library/archive/documentation/FileManagement/Conceptual/FileSystemProgrammingGuide/PerformanceTips/PerformanceTips.html)
warns of faults after truncation. The
[XNU unified buffer cache](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/kern/ubc_subr.c#L1173-L1260)
updates VM size, zeros a resident boundary tail and invalidates discarded pages.

On Windows, [CreateFileMapping](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-createfilemappinga)
can grow the file when a writable mapping is created. Its coherence guarantees
for ordinary I/O are weaker than M46h requires. The documented
[SetEndOfFile](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-setendoffile)
contract requires releasing mapped views and the mapping object first.
That restriction would preclude the live resize demonstration.

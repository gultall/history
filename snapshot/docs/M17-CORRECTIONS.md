# M17 corrective handoff

M17 is **Userspace compositor**. The local branch is `milestone_17_dev`.
The accepted `master` base is `ecf0e83abe1d406665fe0b07ca7ae52104dcc0d1`.
The reviewer exercised `a62af90fab8eb1eaf0778419d92f9b3608951edf` and
recorded the findings at `beedbdeede99c49d6e433e482b16fb5b4cd66a28`.
The corrective source commit is `007d740553333671b246fd6f29b9e32c8f22abd1`,
**Preserve graphics open identity across startup grants**. The following
commit records this handoff and the qualification evidence.
[Independent review](../MILESTONE_REVIEW.md)

## R17-01 · Graphics lease identity

Call 27 stored a supplied live input token on a version-2 graphics open.
Call 38 interpreted the token-bearing file object as a raw-input grant and
rebuilt its open for the child's derived domain. The rebuilt graphics stream
had a new lease identity and could only operate on a newly acquired lease.

The filesystem now binds the token to its file object only when the stream is
raw input. Call 27 still checks the supplied token's type, rights and liveness
and holds its effect gate through handle installation. Raw input and seat
subscriptions still derive and register child queues through the existing startup path.
A graphics grant pins the original object under the parent process table lock
and installs the same object in the child with the requested rights subset.
The shared references keep the open alive across a parent close and in-flight
syscalls. Existing lease retirement, grant rollback and init-only delegation
remain in force. This adds no allocation or lock to the production grant path.

The native authority fixture uses init's live input manager to open and acquire
a version-2 display stream. Init starts the compositor with the usual derived
input domain and closes its display handle before sending START. The child
submits a complete resident frame before ACQUIRE, releases the inherited lease
and proceeds through the normal desktop path. PRESENT returned EACCES on the
reviewed kernel with the test fixture and zero on both corrected CPU profiles.
The authority case also checks that the compositor cannot redelegate graphics
or seat handles, that the original endpoint retires and that the replacement
receives fresh input.

## R17-02 · Graphics syscall reference

The syscall reference now points to call 27 for device open and documents
bootstrap init's production access, the diagnostic profile, both open sizes,
the zero-authority metadata case and exact-open startup grants. The C and Rust
wrapper guidance matches those rules. The native client checks on each
graphics node that an ordinary caller can open either supported metadata
descriptor, stat it as a device and receive ENOTTY from GRAPHICS_INFO. The same
caller receives EACCES for display stream rights with either version. Call
numbers, registers, rights bits and descriptor layouts retain their existing
definitions. [Syscall reference](SYSCALLS.md#m17-graphics-open-and-startup-grants)

## Qualification and impact

The new evidence supersedes the earlier graphics lease, metadata, startup,
input-domain and display recovery results for the corrected source. Historical
implementation and review evidence remains available for the source it tested.
The correction is confined to file-object authority and startup grant identity.
The compositor's surface, admission and memory-accounting mechanisms were not
requalified as a separate matrix.

HANDLE-001 and ALLOC-002 retain the independent dispositions already recorded.
The corrected input runs cover the production-path M17 checks associated with
QUAL-001. The historical seat harness remains open for migration before reuse.
No new debt, disputed finding or founder decision arose. Physical ThinkPad
graphics and pointing-device checks are scheduled for M20. No physical
hardware was exercised for M17.

The corrective implementation is ready for independent re-review. The reviewer
owns the disposition of both findings and the milestone acceptance decision.
[Qualification results and fingerprints](../qualification/evidence/m17-corrections/README.md)

---

## R17-03 · Authorized create publication

The independent reviewer tested `7c8514bffae7c95de053e062c46b7b274ea2bc74`
and recorded R17-03 at `5ffd5708158e639300877343ab3c087dc5093252`.
The accepted base and local branch are listed above.

- `4e8fca5` moves the final authority check before namespace publication and
  adds native coverage for both revocation orders and object kinds.
- `299ac8a` disarms the fixture barrier after the tested syscall so the child's
  identity check cannot reenter the same checkpoint.
- `1f5cb78` updates the historical M9c error fixture to expect EINVAL for a
  version-2 open with a version-1 size and EOPNOTSUPP for unknown version 3.
- The following evidence commit records the results and handoff.

Call 27 previously linked the inode, then took the input-family effect gate
and rechecked the token. When explicit revocation won that window, the call
could return EACCES while the directory still owned the new entry. A native
observer reproduced that visibility against the reviewed kernel while the
creator was still inside the syscall.

Call 27 now resolves the parent and validates the token under its family
effect gate before entering VFS create. It holds that gate until the funded
handle has been installed. Revocation that wins the gate prevents publication.
An admitted create holds the gate through allocation and directory insertion,
so contention on that directory can delay explicit revocation in the same
authority family. VFS releases its directory lock before call 27 takes the
process table lock.
The create path performs no user copy under the gate and the VFS path
acquires no authority locks. A cancelled lock acquisition or other VFS
failure before insertion unwinds private state. Handle storage and identity
are reserved before the operation, and a filesystem object has no fallible
IPC RECEIVE grant on installation. The existing process cancellation rule
allows a committed create to survive retirement of the caller.

Version-1 and zero-authority version-2 creates take no authority gate. A
created regular file or directory carries no input domain. Ordinary device
open preparation still precedes the final authority check and only raw-input
opens retain the token. The call 27 reference and both native bindings
document the create guarantee. The wire layouts, registers, rights and
existing error codes are preserved. [Syscall contract](SYSCALLS.md#call-27-authorized-input-open)

The native fixture places explicit revocation before the final authorization
or after handle installation for both file and directory creates. A separate
process observes visibility while the creator is paused and again after it
returns. Denied calls return EACCES and allow a fresh exclusive create.
Successful calls return handles whose inode matches a fresh lookup, and a
duplicate create returns EEXIST. Cleanup restores the frame and live-slot
baselines on both CPU counts and both input profiles.

The former desktop and input transcripts remain historical. This round
regenerates affected open, raw withdrawal, grants, filesystem and desktop
integration evidence. Independent results for surface transactions, memory
budgets and graphics failure injection still describe the corresponding
unchanged mechanisms. The M9c SMP fixture failed once in its legacy
pinned-close/cwd workload and passed on a repeat with the identical image.
The failing assertion has no line detail and its cause remains open. The
earlier broad heap failure and QUAL-002 retain their prior dispositions.
Physical graphics and pointer checks are scheduled for M20. No founder
decision or disputed finding is pending.

The implementation appears ready for independent re-review. The independent
reviewer owns finding disposition and milestone acceptance.
[Run records and fingerprints](../qualification/evidence/m17-r17-03/README.md)

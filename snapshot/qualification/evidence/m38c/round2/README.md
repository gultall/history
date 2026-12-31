# M38c second-round qualification

The local implementation is based on accepted M38b
`bf4a90b4f85b178278573e55e9ad573f3b1ec55e`. The approved scope is recorded
in `30fd0f20`. The implementation commits are `50277148` for explicit
machine overrides, `ba2a23e8` for scoped service registration and native
authority, and `786613c8` for installer approval and trust-table removal. Commit `32613a91` tracks every
selected one-shot login job and adds the fenced-logout qualification witness.
The production image measured here was built from `32613a91`.

## Implementation

Init resolves service and target configuration before startup. The boot,
login, request and maintenance activation paths use the configured
executables and named grants. The compositor sends private-attachment and
public-desktop readiness on a channel unique to its launch. Login actions
run after public readiness. Compositor retirement closes admissions to its
login before dependent teardown. Init uses a dedicated supervisor stack
for configuration and session preparation. Protected configuration reads
and service spawning check native ACLs on the paths they traverse. The
kernel maps the protected executable snapshot taken during spawn and limits
a grant to the new process.

Local power requests use the kernel-authenticated effective principal and
the live origin login. The sign-in greeter and compositor logout retain
separate grants. Root remount keeps its protected executable witness, fresh
owner verification and one-use grant. Resource Monitor uses the kernel's
termination context and can end a signed-in compositor with logout
confirmation. The dedicated storage qualification build can issue a grant
limited to its pinned disposable fixture. The native reservation code
continues to enforce mounted-media, boot-disk and ownership checks.

Bitblast submits a private, immutable copy of its complete installation
plan to the kernel. A new confined prompt managed by init displays that plan.
Approval is bound to the submitting process and live login. The kernel
checks the complete provisional reservation set and the retained volume
before admitting writes. Cancellation unwinds acquired leases. Commit and
readback use the previously reviewed GPT snapshot. The installer and GPT
backend keep large temporary maps off nested kernel stack frames. The
native ABI reference and C and Rust SDKs describe the revised calls and
the new review operation.

## Measured boot and rebuilds

| Installed KVM marker | Accepted M38b | M38c round two |
| --- | ---: | ---: |
| Firmware and loader median | 5,714.34 ms | 5,659.65 ms |
| Kernel entry to sign-in median | 3,598.24 ms | 3,832.26 ms |
| Total to sign-in median | 9,312.58 ms | 9,480.81 ms |

All ten boots reached the marker. The total median rose 168.23 ms
(1.81%), below the 10% and 250 ms regression threshold. Four vCPUs,
1 GiB RAM, the same enrolled data image, QEMU 11.1.3 and KVM were used.
Other local qualification activity overlapped parts of the interleaved run.
[Timing summary](boot-summary.json) · [Per-boot timings, serial and stderr](boot-runs.tar.gz)

A same-shell warm no-change build took 1.95 seconds. A functional edit to
the power command rebuilt in 1.93 seconds. An added crashd diagnostic
rebuilt in 2.14 seconds. Cargo reused the same kernel for both edits and
both changes were observed after booting their images in KVM. Changes to
the tool environment can invalidate payload reuse. The first invocation
in the same-shell timing series took 39.46 seconds.

The stripped EFI kernel is 7,428,600 bytes. The image scan searched for
the complete packaged ELFs of the migrated commands and services, plus
the qualification probe, and found none of them. The kernel source also
has no executable identity table. The installed splash, `fetch` and
`/sys/summary` reported Milestone 38c and kernel release `0.38.3`.
[Kernel image inspection](kernel-image.json) · [Guest results](guest-results.json)

## Guest coverage

- The normal installer launcher displayed the trusted prompt. Canceling
  left both targets byte-identical. Changing retain to format, substituting
  a different attachment, and making the second reservation busy each
  failed before writes. Each guest verified that a rescan of the first
  disk succeeded before Bitblast ran its own cleanup. The driver verified
  identical target hashes after each failure. A clean split keep-data
  reinstall preserved the entire data disk, booted with the same
  PARTUUID and read the retained file through the guest shell. The fresh
  split path completed both GPT commits, root and data population and EFI
  transfer. An earlier fresh run reached root population and exceeded the
  original five-minute harness timeout, so the later run used a longer
  timeout on disposable tmpfs-backed disk images.
- Resource Monitor displayed ordinary confirmation for an application
  launched under the name `compositor`. Canceling the compositor warning
  preserved the current login and its jobs. Confirming retired them and
  returned to sign-in. The report and native call denied termination of init.
- QEMU exercised machine configuration collision, marked disable and
  override selection, standalone machine services,
  ordinary application reboot in both installed and live sessions,
  maintenance and recovery denial, sign-in power controls, the owner-only
  remount witness and the scoped storage probe. Logout won against a queued
  request in one run. In the opposite ordering logout received EBUSY. An
  injected flush failure returned EIO and the original session remained
  usable for a successful retry. A delegated client was denied under a
  disabled effective Administrator principal and rebooted after that
  principal was enabled. The storage probe exercised out-of-scope denial, a mounted fixture,
  stale revisions, contention, nonowner release and reuse after close.
- Two selected login jobs ran after the same compositor readiness signal
  and produced distinct files in the signed-in user's home.
- Crashd was retired after a durable slot write. Its replacement
  acknowledged the original head once and delivered the next event.
  A runasd replacement recovered the original child with exit status 37,
  one execution and one correlated audit history.
- `just fmt`, the configured `just lint` matrix, fixture-specific
  kernel Clippy, the production build, 91 core tests and 15 init and
  settings assertions passed. Historical first-round qualification is
  recorded separately.

The substitute-disk test used a different live attachment in KVM. Physical
hot replacement and physical hardware were not exercised. Remaining
acceptance checks include independent teardown of shared membership within
a scope, service launch OOM and handle counts, malicious protected-path and
self-declared-role cases, and all prompt, verification, and session-retirement
interleavings. BOOT-002 and BUILD-001 implementation evidence remains in the
first-round report. The ongoing PAYLOAD-001 reference and wrapper
obligation was applied. No debt is closed by this handoff.

The branch is available for independent code review. Full qualification and
milestone acceptance remain open.

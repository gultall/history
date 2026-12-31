# M38c corrective implementation evidence

M38c, **Host build performance**, is on the local branch `milestone_38c_dev`.
Accepted M38b is `bf4a90b4f85b178278573e55e9ad573f3b1ec55e`. The independent
review inspected `c48ad089f811c4df1a06cc49eb652348b3da3592`. The corrected
production runtime ends at `51281b77`. The subsequent commits update
qualification tools, opt-in probes and evidence. The lifecycle fixture uses
`7ab78262` and the exact production kernel from the installed ESP.
[Image and executable fingerprints](image-fingerprints.json) · [Native serial runs](native-runs.tar.gz) [Independent review](../../../../MILESTONE_REVIEW.md#3-findings-and-required-corrections)

## Findings

| Finding | Root cause and corrective change | Verification |
| --- | --- | --- |
| R38C-01 | The resolver discarded membership edges after selecting a set of jobs. It now retains the membership graph and keeps `after` separate from `binds_to`. Init releases the optional `graphical-startup` target at public readiness, preserving shared selections. The supervisor retains a completion handle through an independent retirement. | A native KVM job selected by both targets ran once and survived startup target release. A startup-only job was cancelled and reaped. The running guest preserved the job with only an `after` condition and retired a separate job bound to the released target. The signed-in shell replacement used the same compositor. |
| R38C-02 | The resolver counted implicitly and explicitly selected compositor records without consulting enablement. It now counts only eligible registrations. | An installed KVM guest reached sign-in with its disabled standby selected. Enabling that same standby yielded `EEXIST` before sign-in. |
| R38C-03 | Service paths were flat and machine targets were never discovered. Init and the builder use sibling `services` and `targets` directories. The retained-data reader considers protected legacy flat services, with the canonical machine copy taking precedence. | KVM exercised the canonical machine service and startup target, the marked disable and orphan diagnostics, and the legacy unmarked shell collision. The no-data guest started the shipped service and ran a native command from the read-only system volume. |
| R38C-04 | Call 59 fell through to invalid argument for a mismatched or already-decided ID. The Decide branch returns `ESTALE` for both while keeping argument validation and retirement handling. The C and Rust Decide wrappers already return signed RAX and needed no change. | The bootstrap init fixture issued both negative native calls around a real trusted prompt cancellation. The valid decision succeeded and both disposable disks kept their original digests. |
| R38C-05 | Qualification remains incomplete. | See the tests and open gates below. |
| R38C-06 | Init equated activation with completion policy and authority. The effective record now controls ordinary child launch, completion, backoff and grants. The broker, verifier and desktop channel still prepare their own resources and delegate them only for the configured grant. | Identical init, kernel and service probe binaries exercised a one-shot login job and the same job configured to respawn. The respective child stopped launching at logout. A request companion received zero ordinary grants and native reboot failed. Sign-in, shell replacement, lock and unlock, and broker replacement also ran. |
| R38C-07 | Grants were configured as numeric rights, including fixed capabilities. Fixed grants now take only a name. Directory and seat operations are validated and translated to native rights. Legacy flat grants are interpreted only with their historically valid masks. | The native probe verified LOOKUP-only denied PUBLISH and LOOKUP plus PUBLISH could publish and unlink. A wrong operation rejected the record. The offline `replace-system` command preserved the GPT and data bytes. A marker-only machine override inherited the changed system permissions and a second override replaced the entire grant array. |

The main userspace changes are in [target resolution](../../../../payloads/init/targets.rs),
[configuration](../../../../payloads/init/config.rs),
[supervision](../../../../payloads/init/supervisor.rs),
[sessions](../../../../payloads/init/session.rs) and
[configuration discovery](../../../../payloads/init.rs). Call 57 adds a
bootstrap-only completion-handle operation. Existing PID termination uses
the ordinary principal and target checks. Protected spawn can now load a
protected native snapshot without assigning a privileged service role.
Delegation and scope admission remain kernel operations. Both added ABI
options have C and Rust SDK declarations and a reference. [Native APIs](../../../../docs/SYSCALLS.md#call-57-process-termination-request-m38a)
· [Installer review](../../../../docs/SYSCALLS.md#call-59--local-installation-plan-review-m38c)
· [Configuration contract](../../../../docs/service-authority-proposal.md#configuration-model)

## Validation executed

- The production build and installed and no-data assemblies passed. The
  splash, `fetch` and `/sys/summary` agreed on **Milestone 38c / 0.38.3**.
  Native echo, reading configuration, writing `/tmp`, and ordered shutdown
  passed. The recovery console denied a write under `/etc`.
- `just fmt`, `just lint`, 91 core tests, 17 init and 1 settings tests, and
  3 boot-comparison tests passed. Clippy also checked the opt-in lifecycle payloads. The earlier lock driver first failed on
  its historical label and then on its retired desktop layout. The current
  service harness exercised actual lock and unlock on the corrected guest.
- Interleaved installed boot qualification ran five KVM boots per image.
  M38b median was **9.1059 s**, corrected M38c **9.3445 s**, up **238.6 ms
  (2.62%)**. Kernel and services medians were 3.4042 s and 3.6608 s.
  The comparison did not meet the regression threshold. [Summary and image fingerprints](boot-summary.json)
  · [Per-boot timings and serial](boot-runs.tar.gz)
- The two-vCPU, 512 MiB disk-backed foundation suite passed (1.388× peak
  measured concurrent host vCPU execution). Four-vCPU 512 MiB init
  fixtures also passed child OOM respawn and retained-grant replacement.
  These runs cover their respective guest assertions. [Foundation manifest](manifest.json)
  · [Foundation case](cpu2-ram512.json)
- A maintenance guest fell back from an unavailable sign-in display.
  Its console reported `USER=maintenance`, and native account-file access
  and reboot were denied. The installed `--reply-restart` runas test
  recovered the original child's exit status 37 and observed one execution.
- The opt-in lifecycle image used the unchanged production kernel. Crashd
  and runasd each received `EACCES` from call 41 before the kernel accepted
  init's final startup report. A second public readiness signal left
  login actions at one execution for that login. The native probes also
  rejected fixture provisioning by an ordinary signed-in process and
  refused a grant-bearing launch of an actual executable copied into
  Alice's home.
- Trusted prompt cancellation, native stale and repeated decision rejection,
  fresh split install, and split keep-data reinstall passed under KVM.
  Both installed systems booted with only their target disks attached.
  The retained disk was byte-identical after reinstall. Its data
  PARTUUID was `ARCHIVE-ID-059` and Alice read the
  original file through Terminal. [Cold boot identities](split-cold-boots.log)

## Open gates and observations

The pinned 128 MiB KVM fixture still stops in Limine while reading the
kernel ELF. The same failure was observed in the prior independent review.
The corrected fixture also failed to reach entry when loader randomization
was disabled, default QEMU peripherals were minimized, or the ELF's symbol
table was removed on a diagnostic copy. The 128 MiB real exhaustion and
zero-free retirement assertions are unverified. The 512 MiB tests exercise
a different memory budget. A working fixture or founder disposition is
still required. [Loader witness](loader-128.png)

The ThinkPad and suitable disposable physical disks were unavailable.
Supported-media trusted prompt, cancel, confirmed install, independent
USB-free cold boot and retained-data checks remain unverified on the
designated hardware. The guest evidence covers only the QEMU media.

Additional open guest checks include pressure during protected service
*launch* with handle accounting, readiness from a retired provider, and
the full credential/installer preemption and stale-approval matrix.
Further negative tests are needed for a self-declared role and authority
retirement across protected executable replacement. The reviewed
build performance measurements and historical rollback and power cases
remain attributed to their original revisions. Corrected boot, installed
paths, primary service execution, and installer decision evidence supersede
those portions of the previous qualification.

A separate maintenance repair exercise waited for `repair-sign-in` to return
and timed out on both the reviewed and corrected installed images with the
same injected display setting. The restricted-session checks above passed
before that command. The shared reproduction leaves the cause of the
repair timeout open.

Init owns mutable lifecycle state on its supervisor continuation. The
verifier worker gets immutable request definitions. Kernel login closure
fences new admission before completion handles for that scope are dropped.
The kernel resolves protected paths and borrows the startup grant arrays
inside one spawn transaction. Failure releases staging handles before
publication.

BUILD-001, BOOT-002 and the continuing PAYLOAD-001 obligations remain
recorded for independent disposition. This corrective work leaves required
qualification open.

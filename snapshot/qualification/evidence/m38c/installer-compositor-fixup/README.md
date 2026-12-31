# M38c installer and compositor corrections

The working branch is `milestone_38c_dev` on accepted M38b
`bf4a90b4f85b178278573e55e9ad573f3b1ec55e`. The independent reviewer
tested `dc3fa3b15797303b0792fe4cca3b134b1ab68749` and recorded the
outstanding findings at `3aa56198`. Review and founder observations
through `6f23794b` precede this correction. The final production source
is `d1ac352262014829427b40161b9e680d5cc4331d`. Later code changes are in
qualification drivers and opt-in fixtures. The corrective sequence
starts with `f4033a28` for compositor dependencies, `a87fe25f` for the M17
fixture, `804e9d25` for Bitblast confirmation, `829d9dc8` for the initial
additional witnesses, `d1ac3522` for loader protection, `d2436ce3` for
ELF role-claim coverage, `b9439d75` for held comparison retirement and
`04e912d7` for live installer lease retirement.
[Independent review](../../../../MILESTONE_REVIEW.md)

## Findings

- **R38C-08.** The compositor's special path skipped dependency admission
  and tested only membership when public readiness released graphical
  startup. Init now checks ordering and binding prerequisites before a
  launch and rechecks binding and membership after release. A signed-in
  compositor that must retire closes the login through the existing drain
  path. A startup prerequisite that cannot report readiness times out and
  returns to sign-in. The reviewed image reached desktop readiness and
  timed out waiting for the next sign-in marker in the bound case. On the
  corrected runtime, shared and ordering-only providers survived. Bound
  and startup-only providers closed the login. A disabled standby's
  required readiness prevented compositor launch and led to a new sign-in.
  [Init session](../../../../payloads/init/session.rs) ·
  [Guest driver](../../../../tools/qualify_m38c_services.py)
- **R38C-09.** Bitblast previously delegated approval to a full-screen
  greeter and polled init. The first physical disappearance remains
  unexplained. Bitblast now captures the immutable plan when the operator
  acknowledges the layout, confirms that capture when Install is clicked,
  and draws progress before starting the worker. Cancellation drops the
  capture. Capture, confirmation and worker startup errors stay visible.
  The packaged native executable obtains process-bound authority through
  the read-only system volume. The loader rechecks protection after copying
  the executable to cover a concurrent remount. The kernel still binds
  the approval to the exact process, login, participating disks, revisions,
  GPT edits and partition roles. Both C and Rust wrappers and the reference
  describe the revised operations and error results. Existing disk gates,
  per-open lease cleanup, retained-data inspection and the all-disk
  pre-write check govern the worker.
  [Installer](../../../../payloads/bitblast.rs) ·
  [Call 59](../../../../docs/SYSCALLS.md#call-59--local-installation-plan-review-m38c)
- **R38C-05.** The M17 fixture named a missing icon and omitted target
  records required by the migrated service layout. It reuses a checked-in
  demo icon and packages the applicable targets. KVM passed four-vCPU
  512 MiB normal input and surface isolation, image transaction failure and
  retry, abandoned connection and reconnect, and inherited graphics
  authority cases. The current service suite passed once, respawn and
  duplicate-provider cases with the original configuration override and
  retained-update assertions. The protected broker failed at three
  task-local frame budgets with an unchanged init handle count, then
  started normally. The guest preserved a SEND right to retired compositor
  readiness and got EPIPE after dropping the receive owner. An ELF carrying
  a self-declared storage role received only its configured directory rights
  and could not provision a fixture. A byte-different greeter retained its
  protected ACL and admitted login, an in-flight credential prompt and unlock.
  [M17 driver](../../../../tools/qualify_m17.py) ·
  [Service witnesses](../../../../tools/qualify_m38c_services.py)

The fixture-only installers checked ESTALE for a different ID and repeat
confirmation, with no authority for a second protected Bitblast process.
The retired-login fixture confirmed a keep-data plan and acquired its first
lease. It then closed the login before a write could start. The new login
rejected the old ID and separately denied a home-directory copy. Both
whole-disk hashes matched the originals.
[Approved-plan retirement](approved-retirement.tar.gz) The changed-role, substitute-attachment and busy
second-reservation cases preserved both original whole-disk digests and
verified release of the first reservation through a native rescan. The
substitute-attachment case uses a third guest disk. The physical-media
gate still requires the designated ThinkPad.

The prompt fault fixture exercised sign-in, unlock and credential failure
with configured backoff. The lock preemption case waited for a real
credential prompt before issuing the lock, then verified the canceled
command and resumed the same login. The native broker replacement
fixture recovered exit status 37 and a single durable execution. The
delegated job fixture stopped and resumed a foreground family, interrupted
it, and verified that logout prevented a separate descendant from
writing after its deadline. The held-logout regression delivered a successful
comparison to the old broker, closed the login, observed ENOENT when asking
the new broker to release that comparison, then recorded only the freshly
verified launch in the journal. The separate legacy held-lock observer did
not reach the lock UI. The active-prompt preemption and held-logout runs
provide the recorded lock and retirement observations.
[Service and broker transcripts](services.tar.gz)

## Production images and boot timing

The sandbox hid `/dev/kvm`. The escalated access check succeeded and all
reported guests used KVM. Boot measurements used QEMU 11.1.3 with the same
OVMF, four vCPUs, 1 GiB and fresh snapshots. Other local qualification
overlapped parts of the comparison.

| Median from five fresh boots per image | M38b | M38c |
| --- | ---: | ---: |
| Firmware and loader | 5.798 s | 5.778 s |
| Kernel and services | 3.993 s | 4.313 s |
| Total to sign-in | 9.864 s | 10.122 s |

The median increase was 258.6 ms (2.62%), below the combined threshold.
The prior corrective runtime `804e9d25` measured 9.217 s and 9.481 s on
the same host. Final installed and no-data images passed splash pixel,
`fetch`, `/sys/summary`, native launch, scratch, read-only system and
recovery-shell checks as applicable. The installed release was `0.38.3`.
[Boot summary](boot-summary.json) · [Per-run commands and serial](boot-runs.tar.gz)
· [Image fingerprints](images.sha256)

`just fmt`, `just lint`, focused `console-tests` Clippy,
`git diff --check`, 91 core tests, 18 init tests, one settings test,
three cache tests and three boot-timing tests passed. The production
image is `build/m38c-corrective-final/live-final.img`. The final
image completed fresh and keep-data split installs on disposable
tmpfs-backed KVM disks. Both booted without the live medium. The fresh
system mounted data PARTUUID `ARCHIVE-ID-064` and
admitted the new owner. The reinstalled system mounted retained data
PARTUUID `ARCHIVE-ID-059`, read the existing home file
in Terminal and flushed storage at shutdown. Both retained GPT maps
and the whole retained data disk matched the pre-installation witnesses. Final-image cancellation
preserved both split targets and allowed another capture. A separate
final-image guest remounted the live system volume through its normal
authorized command and then observed Bitblast's executable denial and
shell status 126. The concurrent-remount boundary itself was checked by
source inspection of the one-way write enablement and the post-copy
guard. The first pair of final-image host runs ended on SIGTERM during
installation and supplied progress observations only.
[Final install and cold-boot serial](final-installs.tar.gz)
· [Installed partition and disk fingerprints](installer-layouts.json)
· [Other installer transcripts](installer.tar.gz) · [Progress](fresh-progress.png)
· [Fresh completion](fresh-complete.png) · [Keep-data completion](reinstall-complete.png)
· [Remount denial](remount-denied.png) · [Build and test results](build-results.tar.gz)

The historical host rebuild profiles and unchanged disk migration and
power results retain their original source IDs. The former full-screen
installer and its retry evidence apply to the superseded workflow. The
latest boot timing replaces the previous production boot comparison.
The current branch inherits the founder's recorded disposition of the
128 MiB pre-entry loader limit. No 128 MiB exhaustion or zero-free
retirement result is asserted.

The host is a ThinkPad P16s Gen 4 AMD. The designated ThinkPad P16 Gen 2
and its expendable targets were unavailable. The prior founder-reported
reinstall and file persistence predate this correction. The corrected
media still need the founder's fresh and keep-data physical runs with the
flashed image hash, visible progress, cold boot, target identities and
retained-file readback. BUILD-001, BOOT-002 and the continuing PAYLOAD-001
obligation remain for independent disposition. GREP-001 and DF-001 retain
their existing scopes.

## Reproduction

The production build used `python3 tools/ponderosa.py build --system
--system-image build/m38c-corrective-final/live-final.img`. The
`install-fixture.py` helper used the same enrolled data as the earlier
M38c runs. Use the image paths, full commit IDs, QEMU options and
individual timestamps in the boot summary and run archive to reproduce
that comparison.

- Run `tools/qualify_m38c_services.py` with the installed production
  image and `--compositor-dependencies`. Use an installed opt-in image
  for `--lifecycle-witness --rollback-witness`, `--prompt-retry` and
  `--prompt-preemption`. The opt-in build used
  `PONDEROSA_M38C_SERVICE_TESTS=1`, `PONDEROSA_M38C_LIFECYCLE_TESTS=1`,
  `PONDEROSA_M38C_PROTECTED_OOM_TEST=1` and
  `PONDEROSA_M38C_PROMPT_RETRY_TESTS=1`.
- Run `tools/qualify_m17.py --cpus 4 --ram 512` with cases `normal`,
  `transactions`, `connect` and `authority`.
- Run `tools/qualify_m38c_installer.py` with the live image, a new
  output directory, and `--verify-boot` for approval. Add
  `--retain build/m38c-resub-review/retained` for the enrolled split
  pair. Use `--case cancel` for the keep-data cancellation check.
  For each opt-in negative case, build with
  `PONDEROSA_M38C_STALE_DECISION_TEST=1` and
  `PONDEROSA_M38C_INSTALL_REVIEW_TEST` set to the case name, then pass
  `--case` and `--expect-stale-decision` to the driver.
- Build a broker fixture with `PONDEROSA_M37A_ACCOUNT_TESTS=1` and
  `PONDEROSA_M37A_RUNAS_NATIVE_TESTS=1`. Run
  `tools/qualify_m37a_corrections.py` with `job-lifetime` and
  `held-logout`, and `tools/qualify_m37a_runasd_native.py` with
  `--reply-restart`.

# Gultall workstation capability gaps

**Five of the original 15 workflows are delivered. Ten still have open work.** The highest priorities are preserving a good file when replacement fails and restoring a user's work after disk loss. Both matter before relying on the ThinkPad as the only copy of a project.

This assessment compares the M29b inventory with accepted milestones through M45c, source at `32c9962c` and the [working roadmap](milestones/README.md) on 2026-12-21. It uses existing qualification records, command manuals and source inspection. No fresh guest or hardware runs were performed. Post-M45c changes are identified separately. Proposed checks below do not change milestone acceptance criteria.

P0 covers loss of irreplaceable work. P1 covers important tasks with poor workarounds. P2 covers conveniences with usable alternatives. A delivered workflow can still have narrower defects in the [debt register](qualification/debt/).

## Where work can still be lost

### 1. Protecting unsaved edits — partial

**P0 · [Failed saves](qualification/debt/EDITOR-006.md).** [Editor](payloads/editor.rs#L631) has Undo, discard prompts and a retained dirty buffer on failure. Its [save loop](payloads/editor_buffer.rs#L255) writes chunks directly into the existing file and then truncates it. A later error can leave a mix of new and old bytes. Saving elsewhere can rescue the new draft but cannot reconstruct the original. [JSON Editor](payloads/json_editor/save.rs) and [patch](payloads/commands/definitions/patch.md) already provide examples of staged replacement on native storage.

**P1 · Session exit.** The [session contract](milestones/32/32a.md) tears down applications and jobs on logout. The [desktop action](payloads/compositor/shell_role.rs#L889) requests logout or power transition directly. I found no session-wide opportunity for applications to report dirty work and let the user cancel. A confirmation of the power action alone cannot identify unsaved documents.

**Check.** Run out of space partway through replacing a large file. Verify the original bytes and access rights, keep the draft editable and save it to another volume. Include hard links and destinations without native replacement semantics. With two dirty applications, cancel logout from the second and verify both drafts survive. [M45d](milestones/45/45d.md) owns failed-save protection. Cancellable logout for dirty applications remains unassigned.

### 2. Backup, restore and rescue — open

**P0 · Disk loss.** [M50a](milestones/50/50a.md) schedules incremental file backup and restore through `rsync` and a graphical front end. The two-user replacement-disk recovery check remains unassigned. Native repair, [Trash](payloads/file_manager/trash.rs), removable disks and compressed archives now cover several common accidents. They cannot establish that a replacement disk will restore the same access. [tar](payloads/commands/definitions/tar.md) rejects link entries on extraction, inherits new ACLs and omits restoration of ownership, modes and timestamps. [Individual ACL grants](qualification/debt/FS-013.md) make identity mapping important. [M58b](milestones/58/58b.md) permits system rollback without rolling back data. [M60](milestones/60/60.md) supplies a live environment without a restore requirement.

**Check.** Back up two users to external media, including uncommitted edits, settings, links, explicit grants and denies. Interrupt a second backup and verify the first remains usable. Restore from live media to a replacement disk and verify contents, identities, metadata and actual access as both users.

## Other original gaps with remaining work

| Original workflow | Current assessment | Remaining decision or demonstration |
| --- | --- | --- |
| 3. Application installation and removal | **P1 · Partial.** [Launcher discovery](milestones/34/34a.md) and local executable placement work. [M46b](milestones/46/46b.md) anticipates separately packaged applications and [M48b](milestones/48/48b.md) builds a form package. | No general install inventory or upgrade and uninstall contract. Install two applications sharing a dependency, upgrade one, survive a system update and remove one without losing the other's files, user documents or working associations. |
| 4. Process and service administration | **P1 · Partial.** [Resource Monitor](payloads/commands/definitions/resource_monitor.md) supports authorized termination. [M38b](milestones/38/38b.md) records application faults across reboot. [Init](payloads/init.rs) supervises services. | Expose service status, last failure and restart history, including failed starts that never crash. Diagnose a failed service after reboot, correct it and restart only that service with appropriate authority. |
| 5. Network trust and image checks | **P1 · Open** for shared HTTPS trust. [M49b](milestones/49/49b.md) requires a download. [M59](milestones/59/59.md) explicitly requires HTTPS. **P2 · Scheduled** for optional image verification in [M58b](milestones/58/58b.md). | Agree on shared trust roots and clock diagnostics by the first TLS consumer. Distinguish an incorrect clock from an untrusted issuer. Keep the separately planned operator choice to check or skip an image digest. |
| 6. Shell scripting and job control | **P1 · Partial.** M31 delivered jobs, suspension, pipes, scripts, login startup, globbing and history. The current [shell manual](payloads/commands/definitions/shell.md) includes stdout append added after M45c at `ad5650bb`. [SHELL-006](qualification/debt/SHELL-006.md) still says open. | [M46f](milestones/46/46f.md) owns predicates, argument shifting, conditionals and readable errors. Exercise a failing build step and preserve quoted arguments. Reconcile the append record against its checks before treating it as closed. |
| 7. Native build automation and debugging | **P1 · Partial.** Crash history exists. [M46d](milestones/46/46d.md) owns native compilation and linking, [M47a](milestones/47/47a.md) source-line diagnosis and [M48a](milestones/48/48a.md) the interpreter. | Add a repeatable multi-file build to the on-device workflow. From a clean tree build, reproduce a fault, identify the exact source line, edit and rebuild without host tools. |
| 8. Remote access and file transfer | **P1 · Scheduled.** [Outbound SSH and copy](milestones/52/52a.md), [Git](milestones/52/52b.md) and [inbound login](milestones/52/52c.md) remain future work. | First establish connectivity on the target. [Wired Ethernet](qualification/debt/NET-001.md) and [Wi-Fi](qualification/debt/NET-002.md) have separate ThinkPad milestones. Verify remote work while the local desktop remains usable. |
| 9. Text input and accessible desktop operation | **P1 · Partial.** [UTF-8 paste and echo](qualification/debt/TERMINAL-001.md), emoji rendering and keyboard navigation in individual controls have advanced. [Keyboard settings](payloads/commands/definitions/keyboard_settings.md) cover repeat timing. | [M61a](milestones/61/61a.md) selects a layout. Still verify physical input through a non-ASCII filename and document round trip, keyboard-only login, launch, Open and Save, and visible focus at larger text sizes. [Common text-box clipboard support](qualification/debt/DESKTOP-028.md) remains open. |
| 10. Laptop behavior and offline protection | **P1 · Partial.** [M44](milestones/44/44.md) and [M44b](milestones/44/44b.md) delivered battery status, brightness, lid blanking and configurable lid locking. The [low-charge action](payloads/desktop_shell/policy.rs#L666) warns the user. | Decide what happens unattended at critical charge with dirty documents. Offline data protection still needs a decision about encryption, unlock and recovery. Suspend and hibernation remain deferred. |

## Original workflows now delivered

| Workflow | Evidence and boundary |
| --- | --- |
| 11. Filesystem inspection and repair | [M29b](docs/M29b-IMPLEMENTATION.md) delivered diagnosis, replay and salvage. [M42e](qualification/debt/FS-011.md) covered additional journal recovery. Recovery still depends on surviving media. |
| 12. Search, text processing and archives | [Recursive search](qualification/debt/GREP-001.md), [graphical Find](milestones/34/34c.md), [sorting and checksums](tools/qualify_m31f.py) and [M41d patch and compressed archive checks](tools/qualify_m41d.py#L57) cover the exchange workflow. Archive metadata limits matter separately for backup. |
| 13. Locking and resuming a session | [M34d and M40b](docs/M34d-IMPLEMENTATION.md) support locking and owner reauthentication. [M44b](milestones/44/44b.md) adds lid locking. Timed idle locking is a separate request. |
| 14. Launching graphical applications from a shell | [M32a](milestones/32/32a.md) covers launching Editor and Terminal within the signed-in desktop. Future sandbox restrictions are a separate qualification task. |
| 15. Opening documents across applications | [M39a](milestones/39/39a.md) and [M40e](milestones/40/40e.md) cover associations, Open With, persistent defaults, missing handlers and [open](payloads/commands/definitions/open.md). Uninstall cleanup belongs to application lifecycle. |

## Newly visible gaps

These are additional consequences of workflows now available on the workstation. They are outside the original count. The first two are source-based findings to reproduce. The others have existing records.

### P0 · A successful save can overwrite someone else's newer edit

Two Editor windows can open the same file. The ordinary [Save path](payloads/editor.rs#L613) passes the path and buffer without the version originally loaded. A later save from the older window can silently replace the first window's changes even with ample disk space. Atomic replacement alone would still allow this.

**Check.** Save distinct changes in the first window, then save the stale second copy. Preserve the first version until the user explicitly decides how to resolve the conflict. Keep the second draft available for Save As. Repeat after another program replaces the file at the same path.

### P0 · Interrupted copies can damage an existing destination

Both [cp](payloads/commands/cp.c#L78) and [File Manager](payloads/file_manager/model.rs#L417) truncate the existing destination before the first read of source data. In File Manager the [copy loop](payloads/file_manager/model.rs#L498) can also observe cancellation after truncation. With removable media, unplugging a source partway through updating a good local copy can cost the user the previous destination as well. This concerns replacement of an existing file. A recursive copy that leaves completed files behind is a separate issue.

**Check.** Interrupt a large replacement by disconnecting the source or filling the destination. Verify the previous destination survives, distinguish incomplete new files and report which items completed. Exercise both paths and cancel a File Manager copy after confirming overwrite.

### P1 · Reliability under everyday laptop use

- **Run As responsiveness.** The live ThinkPad desktop stayed up during M46b qualification but stopped responding during a long Run As wait. [DESKTOP-042](qualification/debt/DESKTOP-042.md) tracks the stall for [M47d](milestones/47/47d.md) following partial resolution of [DESKTOP-034](qualification/debt/DESKTOP-034.md).
- **Battery drain with the lid closed.** [POWER-003](qualification/debt/POWER-003.md) records 32.05 W awake versus 21.88 W under Fedora in short, unmatched runs. The unassigned follow-up covers repeat measurements, the USB boot-storage failure seen during selective suspend and PCIe link power. The measured difference is preliminary.
- **Preference persistence.** [POWER-004](qualification/debt/POWER-004.md) reports a lost edit when power settings change rapidly. Verify the effective lid-lock behavior after signing back in, alongside the displayed settings.
- **Storage recovery.** [DEVICE-002](qualification/debt/DEVICE-002.md) tracks a virtual disk going offline after one timeout. Verify recovery or an actionable failure without losing unrelated work in [M45g](milestones/45/45g.md). This observation applies to virtio-blk.

### Desktop workflows and conveniences

- **P1 · Idle privacy.** [DESKTOP-038](qualification/debt/DESKTOP-038.md) requests configurable inactivity timing and an independent lock option. A visible screensaver alone does not authenticate the returning user.
- **P2 · Removable media.** File Manager already offers eject. [FS-016](qualification/debt/FS-016.md) tracks the mismatch between labels and mount paths. [DESKTOP-035](qualification/debt/DESKTOP-035.md) adds optional volume icons, root actions and visible unmount errors. Test duplicate labels, busy volumes and reconnects.
- **P2 · File Manager in [M47e](milestones/47/47e.md).** Track [folders first](qualification/debt/DESKTOP-043.md), [file artwork and previews](qualification/debt/DESKTOP-044.md) and [sort key and direction](qualification/debt/DESKTOP-045.md).
- **P2 · File Manager and session controls.** Track [multi-selection Delete](qualification/debt/DESKTOP-033.md), [persistent hidden-file visibility](qualification/debt/DESKTOP-036.md), [icon layout](qualification/debt/DESKTOP-039.md) and the [unified shutdown dialog](qualification/debt/DESKTOP-037.md). [PDF viewing](milestones/47/47b.md) now has a roadmap entry.
- **P2 · Hub input.** [DEVICE-003](qualification/debt/DEVICE-003.md) records intermittent Bolt pointer slowdown. The latest reported run did not reproduce it. Keep the wired comparison when retesting.

### Hardware portability follow-ups

- [DEVICE-005](qualification/debt/DEVICE-005.md) tracks discovery and qualification of additional built-in trackpads.
- [POWER-006](qualification/debt/POWER-006.md) tracks additional internal panel brightness backends.
- [DEVICE-006](qualification/debt/DEVICE-006.md) tracks native SATA/AHCI disk access and boot.

## Recommended next checks

Start with three disposable files and two Editor windows. Test failed Save, stale Save and interrupted copy independently. Each can lose different work and needs its own observable result. Then run the two-user restore drill on a spare disk. Those four checks would establish how safely the workstation can hold the only working copy of a project.

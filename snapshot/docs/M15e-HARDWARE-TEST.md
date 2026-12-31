# M15e ThinkPad validation — founder approved with OOM exception

On 2026-11-17 the founder reviewed and approved M15e on ThinkPad hardware,
except `/tests/console_probe oom`, which remains blocked by VM-002 and is not
counted as passed. See [the physical confirmation](../qualification/evidence/m15e/physical/founder-confirmation.md).
The checklist below is retained for reproduction. Independent milestone acceptance
remains pending; VM-002 blocks M21 acceptance.

Physical validation/approval is mandatory for M15e acceptance. QEMU results do
not satisfy this checklist. Use the established image/USB preparation and flash
workflow; explicitly identify and confirm the target disk before writing it.

Record the commit, image SHA-256, firmware framebuffer dimensions and date.

Prepared artifacts are `build/m15e/thinkpad.img` (normal) and
`build/m15e/thinkpad-fixtures.img` (opt-in probes/hooks). Their exact hashes are
recorded in [hardware-artifact.json](../qualification/evidence/m15e/hardware-artifact.json).
The normal wrapper has passed a two-CPU QEMU boot with PS/2 and HPET absent;
that check does not qualify the ThinkPad. Artifact preparation wrote no physical disk.

1. Boot the normal image. Observe **Milestone 15e** in the splash, real startup
   progression, filesystem/IPC startup success and the shell.
2. Type/edit commands, use history, verify Shift/Caps/Num Lock and the physical
   indicators. Run `now`, `export CHECK=m15e`, `printenv CHECK` and ordinary file
   commands. Run nested `shell`, execute a command there, then `exit`; verify the
   outer shell is usable.
3. Run `man man`, `man ls`, `man cat`, `man gultallsay` and `man --plain ls`.
   Exercise Space/Page Down/Page Up/arrows and `q`. Check the status row is erased
   and every return has a normal visible cursor and editable prompt.
4. Hold Enter or a navigation key across a handoff. Verify it causes no action in
   the next owner until release and a fresh press. Type during an external
   `sleep` and verify those keys do not become shell commands afterward.
5. With the opt-in qualification image run `/tests/console_probe` and
   `/tests/console_probe oom`; successful runs print `CONSOLE C PASS`. The founder
   approved the physical OOM exception above; that run remains blocked by VM-002.
   Verify the
   background/surviving-descendant output and subsequent prompt remain usable.
6. Run `/tests/console_probe crash`; its expected invalid-opcode fault must leave
   a default-colored visible cursor and working prompt despite partial controls.
   Run `echo recovered`, `ansidemo` and another manual afterward.
7. Record failures separately from successes, including display and keyboard/LED
   observations. Obtain explicit founder approval based on this physical run.

Implementation/reviewer agents must not claim these steps passed without the
actual physical observations and approval.

## Corrective checkpoint

The original approval above predates R15E-01–03. Corrected lifecycle validation
on the ThinkPad remains unverified; obtain renewed physical observations and
founder approval for the corrected artifact. The expanded opt-in fixture requires
real `a` key reports at each `AUTH real key ready`, `CONSOLE real key ready` and
`CONSOLE next key ready` marker (one tap per marker). Automated QEMU driving is
implemented in `just qualify-m15e`. Use serial observations when startup splash
hides a marker. The focused fixture starts only the authority diagnostic and shell;
normal configuration and physical OOM exception retain their original scope.

## Final founder disposition

After corrective review checkpoint `94c8bc6`, the founder instructed “assume
thinkpad approval”. This authorizes acceptance of the corrected M15e submission
without renewed physical evidence. The checklist above remains reproducible;
no new physical run is claimed. The VM-002 physical OOM exception and M21 deadline
remain unchanged. See [the disposition](../qualification/evidence/m15e-founder-disposition.md).

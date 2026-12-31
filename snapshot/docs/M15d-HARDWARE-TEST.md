# M15d ThinkPad physical validation — corrected restoration pending

The founder reported “verified on ThinkPad” after receiving this procedure and
the image hashes on 2026-11-16. See [the confirmation and evidence limits](../qualification/evidence/m15d/physical/founder-confirmation.md).
That confirmation predates R15D-01. The corrected image requires a fresh affected
physical check; the historical confirmation does not qualify the correction.
Independent milestone review and acceptance remain pending. The designated target
is the ThinkPad P16 Gen 2 with its built-in keyboard and panel. The procedure below
is retained for reproduction; QEMU results do not substitute for physical execution.

The implementation handoff identifies a prepared normal USB image under
`build/m15d/thinkpad.img`, produced through the existing `flash_gultall.usb_image`
packaging function. `qualification/evidence/m15d/hardware-artifact.json` identifies
its hash and the source/runtime image hashes. Preparation writes only build
artifacts. Flash a separately selected, confirmed unmounted **whole USB disk**
through the existing guarded workflow; do not select an internal disk:

```sh
just flash-image /dev/SELECTED_USB_DISK build/m15d/thinkpad.img
```

For failure-adapter checks, use the separately identified
`build/m15d/thinkpad-fixtures.img`. The fixtures differ only by adding opt-in
native test programs; all accepted operations use the production interfaces.

1. Boot the normal image. Observe **Milestone 15d**, real startup stages, filesystem
   and IPC completion and the init-started `gultall:/ $ ` prompt on the built-in panel.
2. With the built-in keyboard run `man ls`, `man cat` and `man gultallsay`. Inspect
   readable rich prose, colors/bold, tables, wrapping and the status row. Press
   `q`; confirm default styling, visible cursor and a usable prompt each time.
3. Run `man man`, the long native manual. Use Space/Page Down, Page Up and arrows,
   checking both boundaries and visible row intervals. Return to the first page
   and compare content. Type unused keys, quit and confirm they do not become
   shell commands. Edit a subsequent command with Backspace/history.
4. Run `man --plain man`; verify full readable output with no paging or input
   wait. Exercise missing/malformed/manual identity errors and a subsequent command.
5. Run `sleep 1`, type `echo discard-me` plus Enter while it runs, then verify
   child-time typeahead is discarded. Verify `false`, `echo $?`, environment
   export/printenv, `now`, Caps/Num indicator consistency and shell editing.
6. Boot the identified fixture image. Run `/tests/man_input1 man`; after the
   injected loss verify real-key navigation, q and restoration. Run
   `/tests/man_input2 man` and `/tests/man_input3 man`; inspect read/memory errors,
   default styling/visible cursor and an edited next command. Run
   `/tests/man_input4 man` and verify noninteractive plain fallback.
7. Exercise `/tests/man_alloc0 man`, `/tests/man_alloc68 man`,
   `/tests/man_output1 ls` and `/tests/man_output2 ls`: preparation failures emit
   no partial manual/controls; active errors clean up. Use `echo $?` to verify 1.
   Run `/tests/man_output3 ls`, quit, verify the explicit terminal-restoration
   diagnostic and status 3; run `ansidemo recover` before subsequent visual checks.
   `/tests/man_output4 ls` must navigate/quit correctly with positive short writes.
8. Record any failure without substituting a QEMU result. Founder confirmation
   must explicitly approve this physical validation before independent acceptance.

An actual unplug/replug source-growth test is optional on hardware; production
code failure coverage is recorded separately. Forced termination preventing
userspace cleanup remains the approved M15e limitation; normal error recovery
must not be described as resolving it. Do not mutate the accepted review record
or publish/tag this milestone based solely on this checklist.

## R15D-01 affected physical recheck

Use the new images in `build/m15d-corrections/thinkpad.img` and
`build/m15d-corrections/thinkpad-fixtures.img`, identified by the correction
[evidence manifest](../qualification/evidence/m15d-corrections/hardware-artifact.json).
Apply the same guarded flashing workflow above with the new image path.
On the normal image run `man man`, navigate to the last page, then q. Before
entering any next command, confirm the blue `man rows ... q:quit` status has
completely disappeared from **every** row and the default prompt/cursor are
usable. Repeat with `man ls`, `man cat` and `man gultallsay`.
On the fixture image repeat after `/tests/man_input1 man` and q,
`/tests/man_input2 man`, `/tests/man_input3 man`, `/tests/man_output1 ls`,
`/tests/man_output2 ls` and `/tests/man_output4 ls` then q. Check disappearance
immediately, before `echo $?` or another command can scroll away the evidence.
Retain the expected status-3 failure/recovery check for `/tests/man_output3 ls`.
Report which image was used and physical results; no new physical execution or
founder approval has been recorded for these corrected images.

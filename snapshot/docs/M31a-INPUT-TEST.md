# M31a shell and console qualification

## QEMU

Build the default production GPT image, the opt-in Rust GPT image and the
GPT qualification image with the hosted console probes. Save each before building the
next profile so the qualification runs have separate image paths.

```sh
mkdir -p build/m31a-qualification
just build-system
cp build/gultall-system.img build/m31a-qualification/default.img
GULTALL_M31A_RUST_EVALUATOR=1 GULTALL_M31A_TESTS=1 just build-system
cp build/gultall-system.img build/m31a-qualification/rust.img
GULTALL_M19B_TESTS=1 GULTALL_M31A_TESTS=1 python3 tools/gultall.py build --fixture
cp build/gultall-fixture.img build/m31a-qualification/probe.img

just qualify-m31a --image build/m31a-qualification/default.img \
    --output build/m31a-qualification/default --accel kvm
just qualify-m31a --image build/m31a-qualification/rust.img \
    --output build/m31a-qualification/rust --rust-evaluator \
    --probe-image build/m31a-qualification/probe.img --accel kvm
```

Each run requires a new output directory. Use `--accel tcg` when qualifying
with software emulation. The Rust run exercises the evaluator in Terminal
and the normal boot console, then boots a copy of the same production EFI and
system partitions without the data partition. It checks init's recovery-shell
selection and repeats the text evaluator checks there. The probe run exercises
foreground admission and return, failed SYNC rollback, complete-report
preservation and held state after a partial read, isolation, output ordering
and host-close cancellation. Logs and framebuffer captures are saved in the
output directory.

Both production profiles test in-capacity typeahead and a burst that exceeds
the console FIFO while an ordinary child sleeps. The shell must report the loss
before the prompt, discard the queued command, and accept fresh input with
Caps Lock and Num Lock off. The Rust recovery boot repeats these checks. The
hosted probe verifies that the FIFO's loss generation survives a child's own
SYNC, and that failed SYNC attempts leave recovery pending.

## ThinkPad

Use the designated ThinkPad P16 Gen 2 and its built-in keyboard. Record the
image fingerprint and photographed splash label, console mode, keyboard source,
Caps Lock state and any external keyboard used for comparison. Use a disposable,
unmounted disk with an existing GPT partition for the disk editor checks.

1. In graphical Terminal, run `true` and immediately start typing
   `echo next`, without waiting for the prompt. Repeat, comparing with
   `cd .` and typing after the fresh prompt. Check that the full second
   command executes once. Repeat with `sleep 2` and submit `echo during`
   while it is running. Repeat on the boot text console. In Terminal, enter
   `man terminal`, wait for the pager, and use its navigation and quit keys.
   Check that those keys do not get replayed when the shell returns.
2. With Caps Lock off, use Left Shift for the first character and Right Shift
   for the third in `AzBq`. Run `disk edit` on the disposable disk, choose
   an existing partition, press M and enter the mixed-case name. Check the
   name as typed and as staged. Confirm that releasing each Shift restores
   lowercase. Check a shifted `+` in the resize field and the expected
   case-insensitive units, for example `12 GB` on a suitable disk. Quit the
   editor without writing. Repeat from both console modes.
3. At the boot-console and Terminal prompts, run `echo +?a` using Left Shift
   for `+` and Right Shift for `?`, releasing both before typing `a`.
   Check that the output matches exactly.
4. In Terminal, type `echo ac`. Press Left, type `b`, press Right, type
   `d`, and submit. Check that the cursor follows each edit and the output is
   `abcd`. Press Up to recall that command, Left to move before `d`,
   Backspace to delete `c`, then type `x` and submit. Check for `abxd`.
   Verify that Left and Right stop at the two ends of the input and Up and
   Down still navigate history. Verify Escape returns to a fresh prompt after
   editing a wrapped command.

Record repetitions, exact key sequences and any failures for independent
review. Attach the stage/quit result and relevant photos or logs without
publishing any private data on disks. See the physical gates in
[M31a](../milestones/31/31a.md).

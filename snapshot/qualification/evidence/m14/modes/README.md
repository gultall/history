# M14 boot mode-inventory diagnostic

Runtime commit `69349a537f1bbc46ba3a80111ecd29a1e66f7844`, local
`milestone_14_dev`, adds a Limine revision-1 framebuffer mode inventory.
R8 was built from that clean commit; the manifest identifies production image
and kernel hashes. No bootloader binary or selected-resolution request changed.

Executed and inspected:

- `just fmt lint`: configured formatting and Clippy matrix passed.
- Normal kernel Clippy rerun after adding pre-AP PM sampling: passed.
- `python3 tools/qualify_m14.py --cpus 4`: preliminary full shell/input/clock
  demonstration passed with complete catalogs. Final placement was then moved
  after device discovery, before AP startup, and verified in the exact R8 run.
- `just prepare-m14-hardware build/m14-hardware-r8`: full shell/echo/failure
  production builds passed, including the existing Milestone 14 version handoff.
- `just qualify-m14-usb build/m14-hardware-r8`: exact shell/echo/failure files
  passed four-CPU QEMU demonstrations without HPET. The shell test checks each
  display's sequential catalog length and presence of its active mode, plus
  existing input, filesystem/environment/PATH, clock, clear and respawn behavior.

Final QEMU reports response revision 1, two displays and 30 modes per display;
each active mode is 1920x1200x32. These are QEMU's modes, not ThinkPad evidence.
Catalog output occurs after BOOT 9 and before BOOT_RECLAIM, while loader storage
is live. PPM captures are losslessly compressed. No test was added to simulate
malformed loader pointers or an old response; those optional diagnostic branches
were reviewed, and ABI sizes/offsets are checked at compile time against the
vendored header. Display adoption continues to use the revision-zero prefix.

The physical R7 report remains in ../physical/r7-founder-report.md. The ThinkPad
mode inventory, Num Lock indicators and remaining hardware criteria are still
unverified. No syscall/wrapper change, technical-debt closure, milestone approval,
merge, tag or remote publication is claimed.

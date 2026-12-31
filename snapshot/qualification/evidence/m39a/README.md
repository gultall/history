# M39a implementation qualification

The accepted reference is M38c at
`7e54e6aa0aef5070f42806c1cb65429dab3ad791`. The tested M39a runtime is
`214fbea66e4a8adeac32713da51beccd5a604483`. Build both with the standard
production build. Use a standalone worktree for the M38c build. The first
attempt nested the worktree under the main checkout, and Cargo concatenated
the parents' and worktree's Rust flags. The resulting kernel had an empty
linker image span and exited before activating its page tables. The
standalone build restored the correct image extent.

Assemble disposable installed disks with the same enrolled data using
`qualify_m32a_login.boot_image(..., installed_mode=True)`. The graphical
driver prepares test operands, then uses guest keyboard and pointer input
to drive the running programs. It observes scanout and reads disk witnesses
from the guest. The manifest files, file transfers, ACL edits, and program
launches are performed by the guest.

```sh
python3 tools/ponderosa.py build --system --system-image build/m39a-system.img
python3 tools/qualify_m39a.py build/m39a-system.img ENROLLED build/m39a-desktop-final --accel kvm
python3 tools/qualify_m39a.py build/m39a-system.img ENROLLED build/m39a-corrupt-final --accel kvm --corrupt-stock
python3 tools/qualify_m39a.py build/m39a-system.img ENROLLED build/m39a-defaults-final --accel kvm --directory-defaults
PONDEROSA_M33_PROBE=1 python3 tools/ponderosa.py build --system --system-image build/m39a-abi-probe.img
python3 tools/qualify_m39a.py build/m39a-abi-probe.img ENROLLED build/m39a-abi-02 --accel kvm --abi-probe
```

The [visual comparison](ui-comparison.png) shows the supplied references
on the left and installed guest capture on the right, in Permissions,
Change Icon, and Open With order. The guest uses the existing window
chrome and dark theme. The Properties pages occupy the File Manager
client area. The Permissions page shows stable UUIDs, two independent
default policy scopes, and all four native rights. Change Icon offers
the shipped and folder-local choices, with decoded artwork in the preview.
Open With uses explicit Open Once and Set as Default actions. The gallery
currently has three shipped IDs.

[Built-in fallback](built-in-fallback.png) · [Shell ACL witness](acl-shell.txt) ·
[Native ABI probe](abi-probe.txt) · [Kernel release from sysfs](sys-summary.json) ·
[Kernel release from fetch](fetch.txt)

[Final boot comparison](boot-summary.json) · [Per-boot records](boot-runs.tar.gz) ·
[First reference build diagnostics](initial-reference-diagnostic.tar.gz) ·
[Production and installed image hashes](images.sha256)

The [guest records](desktop-runs.tar.gz) include the splash and the same
shared JSONC file opened under the two users' different defaults. The
M33 native ACL probe fixture used runtime commit `d69a2042`, before the
two userspace navigation corrections. The Call 27 implementation and
probe were the same in that fixture and the final source.

[Selected duplicate Find result](duplicate-result.txt) ·
[Saved association](association.jsonc) · [Directory defaults](directory-defaults.png) ·
[Directory ACL witness](directory-defaults.txt)

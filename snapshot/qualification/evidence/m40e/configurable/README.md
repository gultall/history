# M40e configurable file associations

The runtime is `5ff0f715950e912e96821a65fd546f7d49cb9198`, based on accepted
M40d `7c6ffde6b7d0acaed9e4fb82ab9aac0eaaf02b4b`. The packaged maps and
personal profile use the same schema. The runtime opens a fresh snapshot for
each action. Writes to the personal profile use conditional replacement.

```sh
python3 tools/ponderosa.py build --system --system-image build/m40e-mappings-final.img
just qualify-m40e build/m40e-mappings-final.img build/m40a-vm004-boot-candidate/boot.img build/m40e-mappings-final-guest --mappings --accel kvm
just qualify-m40e build/m40e-mappings-final.img build/m40a-vm004-boot-candidate/boot.img build/m40e-mappings-regression --accel kvm
```

The production build, `just fmt`, `just lint`, `just test-file-manager`, and
`just test-settings` passed. The focused host suites passed 18 UI, 23 Find,
42 File Manager, and 15 settings tests, including alias reassignment,
case-insensitive lookup and independent default overrides. No syscall ABI
changed.

## Installed guest

The mapping-editor scenario passed on KVM. In the guest, File Associations
created the Notebook type, assigned it to Editor, renamed the label and
edited its extensions. The test reassigned the shipped `.txt` extension,
verified each profile entry, and opened `example.RENAMED` in Editor with
shell status 0. Selecting **Ask each time** brought up Open With for the
same file. Cancelling returned status 1. Removing the type cleared its
active alias mappings.
[Settings](association-selected.png) · [Editor](custom-mime-opens-in-editor.png) · [Chooser](custom-ask-chooser.png) · [Guest serial](mappings-serial.log.gz)

The installed association regression passed on the same image. It verified
File Manager, Find, a desktop shortcut and shell `open`, including preference
isolation across two users, legacy exception and type resets, unavailable
handlers, and the long native pathname. The splash displayed Milestone 40e,
and both version reports showed 0.40.5.
[Regression serial](regression-serial.log.gz) · [fetch](fetch.txt) · [/sys/summary](sys-summary.json)

## Boot-time comparison

Five fresh snapshot boots per image reached graphical sign-in using four
vCPUs, 1 GiB RAM, KVM, the same QEMU and OVMF, and identical enrolled data.
Both enrolled partitions had SHA-256
`addc5bca5e50dc037795a1195518b1bfe3d8fa59bc30c1d4307ddc54dc653922`.
The total median rose from 9,320.52 ms to 9,334.59 ms, a 14.07 ms increase
(0.15%) within the qualification threshold.
[Boot summary](boot-summary.json) · [Individual runs](boot-runs.tar.gz)

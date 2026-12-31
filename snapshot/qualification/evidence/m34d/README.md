# M34d qualification

Runtime source is `d8d47504cf14d0ed951bf2eca3c914ee708dacef`. The guest ran
QEMU 11.1.3 with KVM on Linux 7.3.3, four vCPUs, 1 GiB of RAM and an 800×600
desktop. The host could read and write `/dev/kvm` after escalation. The guest
signed in as Alice using a disposable copy of the enrolled M33 fixture.

```sh
python3 tools/ponderosa.py build --system --system-image build/m34d-check.img
just --tempdir /tmp qualify-m34d build/m34d-check.img build/fix33-fresh-a/split/other.img build/m34d-verified --accel kvm
```

| Artifact | SHA-256 |
| --- | --- |
| Production disk | `42f7d86b2f55dcd91bd506440b3058b00986e747f415090e23698b36b663c5b2` |
| Unmodified enrolled data fixture | `b3f323be8db23872fc081b66889d496f01b575746d40a89b3f173afc0d587846` |

- The built image displayed the configuration-driven version.
  [Splash](version.png)
- Ctrl+Alt+Del opened Ponderosa Security. Escape and Cancel restored the
  same active Editor window. [Action dialog](session-actions.png)
- The wallpaper and password-only form replaced the entire desktop. The
  other fixture account's valid password was rejected. A native shell job
  wrote a marker between two disk snapshots, both taken while the session was
  locked. [Lock](lock-screen.png) · [Rejected password](other-account-password-rejected.png)
- The same Editor window returned after two owner unlocks. The saved file
  matched the pre-lock unsaved bytes. Logout returned to the ordinary greeter.
  [Before](unsaved-editor.png) · [After](same-editor-after-unlock.png) · [Guest serial](lock-serial.log.gz)
- Restart reached the greeter again. Shut down reached QEMU's guest-off
  state after native storage flush. [Power serial](power-serial.log.gz)

A fault run copied the production disk, removed
`/usr/fonts/LiberationSans-Regular.ttf` from the system partition with
`debugfs`, then booted the live account and selected Lock. All three
helpers exited after spawn during font initialization. The driver observed
concealment and session teardown without an unlock acknowledgment.
[Fault serial](failed-helper-serial.log.gz)

Full local captures and disks are in `build/m34d-verified/`,
`build/m34d-switcher-final/` and `build/m34d-failed-helper/`.

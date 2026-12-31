# M30a corrective qualification

Production and separately labelled replacement images were built from
`71e5d1a09c57602065c0caf88d00c9ad6b8e3f18` (tree
`18c199216715d6b7149846493593ec4a2591f866`). Subsequent commits add
qualification, ABI reference clarification and handoff records. The
reviewed production image from `8f66278` was copied before rebuilding so
the negative controls used the exact reviewed bytes.

| Artifact | SHA-256 |
| --- | --- |
| `build/m30a-corrective/system.img` | `a8b7e4360e441c97b9e40fb0cbc0b3888d31a057d1b52d64686865d8e326f895` |
| `build/m30a-corrective/replacement.img` | `1b2e6e4e4bd151d73009d40c4dc3193d22cc40598718f3ec0cc838c83720e0f6` |
| Reviewed production image, `prior-system.img` | `254ff2513e850739b7f0db9dc09ac362ab2e9fd1be707f24cba6d5357c1f44a8` |
| Reviewed replacement image, `prior-replacement.img` | `c8ee7146dee858877ecfee3243e99eca0c458c5c779bc222f51e5f282f11843d` |
| Corrected Bitblast binary on both live images | `7d6cee33c255ffc5ae9223c109e75888dcdcb11036d5cab8eb91030e41fe60d2` |
| Production kernel in both reviewed and corrected installer ESP payloads | `3ed39fb03d864f8a236b2e5c2169c38e10b432f3713df16e666a4c33b08cec6a` |
| Replacement kernel in both reviewed and corrected installer ESP payloads | `83bec638d8526dea96c0f9d9f2c3113115eb4eb71f966540bc5db59bf904d395` |
| Production root tar in both reviewed and corrected live roots | `e16fde4a80db0bc266f7ec9718ecd4f7207d54163125a42ecf8b994b90492630` |
| Replacement root tar in both reviewed and corrected live roots | `86f01c06bb71a830536709380bedcd7db723ba319d1dac6982d5e9bab2a164af` |
| Data inventory tar on all three live images | `8f968a34e8dd7cf8797b1dd0e4ce99aebaacc76e466b069f09b03ba30c4793d8` |

Linux 7.3.3-300.fc45.x86_64, QEMU 11.1.3, rustc 1.99.0. The sandbox
did not expose `/dev/kvm`. The escalated readability and writability
check succeeded. Guests ran with KVM, four vCPUs and 1 GiB RAM. Each write
targeted a disposable regular image file. The test host supplied input,
captured the guest scanout and inspected offline disk copies.

## Commands and results

- `just fmt`, `just lint` and `just build-system` passed. The replacement
  build used
  `PONDEROSA_VERSION_CONFIG=build/m30a-reinstall-version.jsonc python3 tools/ponderosa.py build --system --system-image build/m30a-corrective/replacement.img`
  with the separate label **Milestone 30a Reinstall**. Live production
  `/etc/version.jsonc` matched the authoritative config byte for byte.
- `just test-window-policy` passed 25 tests. The three Bitblast size tests
  and one SHA-256 streaming test passed in a Rust harness importing both
  production modules. The 14 command metadata tests, Python compilation
  of the changed runners and `git diff --check` passed.
- `just qualify-m30a` completed both layouts and exited zero. Each fresh
  install booted without the live medium. The installed guest read back the
  file written under its writable data volume and the same-disk guest read
  the preserved spare file after mounting it under `/mnt`. The guest showed
  **Milestone 30a** and later **Milestone 30a Reinstall** in actual splash
  pixels. It omitted Bitblast from the installed root and Menu. Cancelling
  each replacement preserved both full disk hashes. Successful replacements
  preserved the identity, geometry and bytes of each retained partition
  before the first boot, and each replacement guest read the original file.
  The matched data SHA-256 was
  `e7df04a6785cdc4f65c9f118d41553f97805e341371749d6c3aabb46916ef194`
  on the same disk and
  `ed71a34585aa8ba6c53fb32cf7ecf1de94e3b32ed66f6d13fa6c73d024d6f1ce`
  on the split disk. A detached installed Terminal displayed the
  root-remount record after starting `dmesg -w` and cancelled follow on close.
- The finding regressions ran from `tools/qualify_m30a_corrections.py`.
  The MBR and cloned-GPT cases exposed an enabled **Install** action on
  the reviewed image and blocked it on the corrected image. The changed
  root case produced a changed target hash on the reviewed image. On
  the corrected image it stopped in release preflight with -74 and
  preserved the entire target hash. The C payload passed length and
  alignment checks through the native syscall.
- A guest truncated the live ESP artifact to seven bytes after publication
  of the target GPT. The installation still completed through ESP readback.
  Offline FAT inspection found the expected kernel byte for byte and
  verified the configured root and data PARTUUIDs against the target GPT.
  The outer test process received SIGTERM after printing its result during
  guest teardown. The guest captures and offline checks record the completed
  installation.
- Injected errors on the second disk's GPT flush and on fresh data
  population produced stopped screens. Both the root and EFI spans on
  the boot disk still contained only zeros in each case.
- A rescan after review advanced the target revision. Reservation failed
  and the target remained byte-identical.
- A KVM guest refused to resize a retained M29a-style ext4 partition.
  A 1 MiB root, a 1 MiB split-data proposal and an ESP one sector short
  of the prepared image each blocked confirmation and preserved both whole
  disks. Explicit replacement with corrected capacities installed on the
  original fixture. The workspace-backed attempt was interrupted during ESP
  transfer. The repeat using disposable tmpfs images completed.
- Offline `e2fsck -fn` passed on the fresh root and data from the explicit
  DOS-map replacement and on the roots and retained data for both replacement
  layouts, including the 1 GiB same-disk root. All 71 root entries and 12
  data inventory entries matched, including file bytes, types, modes, and
  link targets.

The main commands can be repeated with new output directories.

```sh
python3 tools/qualify_m30a_corrections.py \
  --image build/m30a-corrective/system.img --accel kvm \
  --output build/m30a-corrective/repeat-findings
just qualify-m30a --image build/m30a-corrective/system.img \
  --replacement build/m30a-corrective/replacement.img --accel kvm \
  --output build/m30a-corrective/repeat-integration
```

## Captures

- [MBR in free-space mode](mbr-blocked.png)
- [MBR after explicit replacement choice](mbr-replacement.png)
- [Equal split GPT disk GUIDs](clones-blocked.png)
- [Corrupted release stopped in preparation](release-stopped.png)
- [Live ESP artifact truncated after target GPT publication](live-esp-mutation-size.png)
- [Completed installation after live ESP mutation](live-esp-mutation-complete.png)
- [Second GPT commit failure](second-gpt-stopped.png)
- [Fresh data population failure](data-write-stopped.png)
- [ESP one sector short blocked in review](short-esp-blocked.png)
- [Live kernel follow after detached boot](installed-follow.png)
- [Split replacement splash](split-replacement-splash.png)
- [Original file read from split retained data](split-replacement-content.png)

## Prior qualification and physical gate

The earlier installer screenshots and runtime results describe the reviewed
image. The changed installer paths are covered by the regenerated results
here. Each kernel and installed root archive matches its reviewed equivalent
byte for byte, as does the compositor, so the prior boot-ambiguity,
large-file and held-key subsystem evidence remains applicable to those
components. The prior independent review records what was tested and retains
its disposition of KLOG-003. [Independent review](../../../MILESTONE_REVIEW.md)

The designated ThinkPad was unavailable in this corrective session. The
founder's previous observations apply to the reviewed image. Corrected
USB installation and NVMe cold boot with the USB removed, exact GPT/PARTUUID
backing identifiers, the persistence check and the physical DESKTOP-004
press, hold, release and focus-transfer checks remain unverified.

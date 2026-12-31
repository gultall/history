# M41d R41D-08 corrective qualification evidence

- Runtime commit: `2170ac787d46469f7b7ccff1aa58f551e75f2f7c` (on `milestone_41d_dev`, following review return `3a33ef2e`)
- Production system image: `build/m41d-fixup3-system.img`
- System image SHA-256: `c06180f4869ae6141be85e9bbff1b88cc2371a134cda374e05963fe160b2412b`
- Enrolled fixture: `build/m40a-vm004-boot-candidate/boot.img`
- Accelerator: KVM (4 vCPUs, 1 GiB)

## Commands executed

```sh
just fmt
clippy-driver --edition=2024 --crate-type=rlib --crate-name ponderosa_syscall --target x86_64-unknown-none payloads/lib/ponderosa.rs -o build/libponderosa_syscall_lint.rlib -D warnings -D clippy::undocumented_unsafe_blocks
cargo clippy -p ponderosa-kernel --target x86_64-unknown-none --all-targets -- -D warnings
cargo clippy -p ponderosa-kernel --target x86_64-unknown-none --all-targets --features qualification -- -D warnings
cargo test -q -p ponderosa-core
PYTHONPATH=tools python3 -m unittest test_command_metadata test_version test_ponderosa

PYTHONPATH=/tmp/ponderosa-m41c-review-meson \
  PONDEROSA_MESON=/tmp/ponderosa-m41c-review-meson/bin/meson \
  python3 tools/ponderosa.py build --system --system-image build/m41d-fixup3-system.img

python3 tools/qualify_m41d.py \
  build/m41d-fixup3-system.img \
  build/m40a-vm004-boot-candidate/boot.img \
  build/m41d-fixup3-run \
  --build-date 2026.12.13 --accel kvm

sha256sum -c qualification/evidence/m41d/fixup3/images.sha256
```

## Results

- `just fmt`: pass
- `ponderosa_syscall` Clippy and kernel Clippy (production and `qualification` profiles): pass (0 warnings)
- `cargo test -q -p ponderosa-core`: 100 passed, 1 ignored (`fedora_trackpad`)
- Python unit tests (`test_command_metadata`, `test_version`, `test_ponderosa`): 46 passed
- Installed KVM qualification: 107 Terminal batch cases passed (all 106 non-probe success cases asserted empty stderr), live interactive `sed` passed, splash verified `Build M41d (2026.12.13)`, `fetch` / `/sys/summary` reported kernel release `0.41.4`, and the delegated `runas Administrator` check (`mlibc_posix_probe admin-handle-acl`) passed on the administered primary data volume:
  - Administrator-owned regular file (`owner=r, world=none`) created and reopened with `PONDEROSA_FS_READ` alone succeeded on Call 55 `PONDEROSA_ACL_HANDLE | PONDEROSA_ACL_INSPECT`.
  - Foreign-owned (`alice`, `world=none`) regular file on the same administered volume returned `-EACCES` on a `PONDEROSA_FS_READ`-only handle and succeeded on a `PONDEROSA_FS_READ | PONDEROSA_FS_METADATA` handle.
- Fingerprints: [images.sha256](images.sha256) (`sha256sum -c` verified)
- Guest outputs, errors, and statuses: [terminal.json](terminal.json)
- Boot splash witness: [splash-version.png](splash-version.png)

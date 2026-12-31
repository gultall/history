# M41d R41D-04 corrective qualification evidence

- Runtime commit: `2137ac4f7de41014c06740d28c7d1cdac22e9768` (on `milestone_41d_dev`, following review return `2c6147ad`)
- Production system image: `build/m41d-fixup2-system.img`
- System image SHA-256: `6a00992e09656ace9032818ba72122636c7ef54e36db4dcc4143c67c566774a3`
- Enrolled fixture: `build/m40a-vm004-boot-candidate/boot.img`
- Accelerator: KVM (4 vCPUs, 1 GiB)

## Commands executed

```sh
PYTHONPATH=/tmp/ponderosa-m41c-review-meson \
  PONDEROSA_MESON=/tmp/ponderosa-m41c-review-meson/bin/meson \
  python3 tools/ponderosa.py build --system --system-image build/m41d-fixup2-system.img

just fmt
cargo clippy -p ponderosa-kernel --target x86_64-unknown-none --all-targets -- -D warnings
cargo clippy -p ponderosa-kernel --target x86_64-unknown-none --all-targets --features qualification -- -D warnings
clippy-driver --edition=2024 --crate-type=rlib --crate-name ponderosa_syscall --target x86_64-unknown-none payloads/lib/ponderosa.rs -o build/libponderosa_syscall_lint.rlib -D warnings -D clippy::undocumented_unsafe_blocks
cargo test -q -p ponderosa-core
PYTHONPATH=tools python3 -m unittest test_command_metadata test_version test_ponderosa

python3 tools/qualify_m41d.py \
  build/m41d-fixup2-system.img \
  build/m40a-vm004-boot-candidate/boot.img \
  build/m41d-fixup2-installed-3 \
  --build-date 2026.12.13 --accel kvm
```

## Results

- `just fmt`: pass
- Kernel Clippy (production and `qualification` profiles) and `ponderosa_syscall` Clippy: pass (0 warnings)
- `cargo test -q -p ponderosa-core`: 100 passed, 1 ignored (`fedora_trackpad`)
- Python unit tests: 46 passed (including `SbaseAttributionTests`)
- Installed KVM qualification: 107 Terminal batch cases passed (all 106 non-probe success cases asserted empty stderr), including:
  - `gzip-acl-r-only-*`: owner-read-only (`owner=r, world=none`, without `WRITE` or `METADATA`) round-trip preserving exact ACL
  - `gzip-foreign-owner`, `gzip-foreign-intact`, `gzip-foreign-no-output`: refusal to convert a file owned by another principal (`SYSTEM`), leaving input intact and no `.gz` output
  - `hosted-regression` (`mlibc_posix_probe`): Call 55 `PONDEROSA_ACL_HANDLE` positive and negative checks, including post-rename identity-bound inspection, post-rename detached-entry `ENOENT` edit rejection leaving replacement path untouched, owner-without-`METADATA` handle inspect, non-owner handle `METADATA` enforcement, and flag/length/handle error checks
  - Live interactive `sed` input passed, splash verified `Build M41d (2026.12.13)`, and `fetch` / `/sys/summary` reported kernel release `0.41.4`.
- Fingerprints: [images.sha256](images.sha256)
- Guest outputs, errors, and statuses: [terminal.json](terminal.json)
- Boot splash witness: [splash-version.png](splash-version.png)

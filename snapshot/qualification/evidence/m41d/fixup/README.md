# M41d corrective qualification evidence

- Runtime commit: `f7e6d933431825649d47733e78130fcc9f8c4c3f` (on `milestone_41d_dev`, following review return `7a418e16`)
- Production system image: `build/m41d-fixup-system.img`
- System image SHA-256: `0fb88788745268f01d6ed1c04ae375d08ad30804e599e30bcf2fb35f0847e8ef`
- Enrolled fixture: `build/m40a-vm004-boot-candidate/boot.img`
- Accelerator: KVM (4 vCPUs, 1 GiB)

## Commands executed

```sh
PONDEROSA_MESON=/tmp/ponderosa-m41c-review-meson/bin/meson \
  python3 tools/ponderosa.py build --system --system-image build/m41d-fixup-system.img

just fmt
cargo test -q -p ponderosa-core
PYTHONPATH=tools python3 -m unittest test_command_metadata test_version test_ponderosa

python3 tools/qualify_m41d.py \
  build/m41d-fixup-system.img \
  build/m40a-vm004-boot-candidate/boot.img \
  build/m41d-fixup-installed \
  --build-date 2026.12.13 --accel kvm
```

## Results

- `just fmt`: pass
- `cargo test -q -p ponderosa-core`: 100 passed, 1 ignored (`fedora_trackpad`)
- Python unit tests: 46 passed (including `SbaseAttributionTests`)
- Installed KVM qualification: 99 Terminal batch cases passed (all 98 non-probe success cases asserted empty stderr), live interactive `sed` input passed, splash verified `Build M41d (2026.12.13)`, and `fetch` / `/sys/summary` reported kernel release `0.41.4`.
- Fingerprints: [images.sha256](images.sha256)
- Guest outputs, errors, and statuses: [terminal.json](terminal.json)
- Boot splash witness: [splash-version.png](splash-version.png)

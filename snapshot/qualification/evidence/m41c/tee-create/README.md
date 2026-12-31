# M41c R41C-05 qualification

The correction and installed probe were built from
`46d2af1c3ea8804ce3d5653c9cb3adb25f04a5e2`. The reviewed image was built
from the previous correction at `d1530b89` and reviewed at `6896186b`.
The first regression run used that reviewed image. Default and append
mode both returned 1 with ENOENT, with stdout intact and both link
referents absent. The old hosted probe predates the new test subcommand.

```sh
export PONDEROSA_MESON=/tmp/ponderosa-m41c-review-meson/bin/meson
export PYTHONPATH=/tmp/ponderosa-m41c-review-meson
export SOURCE_DATE_EPOCH=1797116400
python3 tools/ponderosa.py build --system \
  --system-image build/m41c-tee-final-system.img
sha256sum -c qualification/evidence/m41c/tee-create/images.sha256
python3 tools/qualify_m41c.py build/m41c-tee-final-system.img \
  build/m40a-vm004-boot-candidate/boot.img \
  build/m41c-tee-final-installed --build-date 2026.12.12 --accel kvm
just fmt
just lint
cargo test -q -p ponderosa-core
PYTHONPATH=tools python3 -m unittest test_command_metadata test_version test_ponderosa
```

The host provided Meson 1.9.2 and QEMU 11.1.3. The sandbox hid `/dev/kvm`,
and the host read/write check and KVM runs used escalation. The build
and lint output is in `build/m41c-tee-final-build.log` and
`build/m41c-tee-lint.log`. The original failure is in
`build/m41c-tee-before.log`. A preliminary corrected guest passed the
tee command status checks and exposed a fixture dependency on mlibc's
unimplemented `access()` sysdep. The final probe checks absence using
`open(O_RDONLY)`.

The final installed run passed on KVM with four vCPUs and 1 GiB. All 84
batch cases passed, including the 18 manuals, the hosted POSIX regression
and the create-through-link probe. Live watch cancellation and shell
recovery, typed tee input and xxd byte skipping passed. The splash pixel
check matched M41c, the source, generated and installed version files
matched byte for byte, and `fetch` and `/sys/summary` reported `0.41.3`.
[Guest outputs and statuses](guest-witnesses.json) · [Image fingerprints](images.sha256)

The production build, formatting, full lint matrix, 100 core tests and
45 Python tests passed. The core suite ignored the Fedora trackpad fixture
that requires a physical capture. The installed guest exercised two append
opens and confirmed preservation of existing bytes. The simultaneous
creation retry was inspected in source and was not forced in the guest.
M41c has an installed Terminal gate and no separate physical hardware gate.

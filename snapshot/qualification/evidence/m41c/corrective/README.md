# M41c corrective qualification

The production image was built from the runtime and packaged inputs at
`d1530b89949bce90508a52c717d6e991efcb3e32`. The subsequent runner changes
affect the disposable test script and interactive assertions. Run these
commands from the repository root. The Meson executable came from the local
Meson 1.9.2 installation.

```sh
export PONDEROSA_MESON=/tmp/ponderosa-m41c-review-meson/bin/meson
export PYTHONPATH=/tmp/ponderosa-m41c-review-meson
export SOURCE_DATE_EPOCH=1797116400
python3 tools/ponderosa.py build --system \
  --system-image build/m41c-fresh-corrections-final-system.img
sha256sum -c qualification/evidence/m41c/corrective/images.sha256
python3 tools/qualify_m41c.py build/m41c-fresh-corrections-final-system.img \
  build/m40a-vm004-boot-candidate/boot.img \
  build/m41c-fresh-corrections-installed-pass --build-date 2026.12.12 --accel kvm
just fmt
just lint
cargo test -q -p ponderosa-core
PYTHONPATH=tools python3 -m unittest test_command_metadata test_version test_ponderosa
```

The production build, formatting, lint, 100 core tests and 45 selected
Python tests passed. The core suite ignored the Fedora trackpad fixture,
which requires a hardware capture. The build and lint logs are
`build/m41c-fresh-corrections-final-build.log` and
`build/m41c-fresh-corrections-lint.log`.

The reviewed image failed the earlier regression batch as expected. The
reviewed fingerprint is recorded alongside the corrective image in
[images.sha256](images.sha256). Original witnesses and run output are in
`build/m41c-fresh-corrections-before/` and
`build/m41c-fresh-corrections-before.log`. The first two corrective runs
surfaced test-fixture errors involving a directory redirection, an added
entry in the existing tree fixture and conflicting output redirections in
the touch preservation test. The runner was corrected and the same
production image was reused.

The final installed run passed on QEMU 11.1.3 with KVM, four vCPUs and
1 GiB. All 69 batch exits, 18 embedded manuals and interactive checks
passed. The guest showed the expected splash label, and both `fetch`
and `/sys/summary` reported `0.41.3`. The installed `/etc/version.jsonc`
agreed with the source label. The data partition snapshot confirmed
matching access and modification times on the reference, the link
updated by `-h`, and the new and preexisting referents.
[Guest witnesses](guest-witnesses.json)

Host Clang AddressSanitizer and UndefinedBehaviorSanitizer checks passed 100
deterministic piped unified comparisons, applying each emitted change with
`patch` and checking the resulting bytes, plus two binary comparisons.
A test that intercepted the exclusive create in `touch -r` created and
wrote the target between lookup and open. Touch applied the reference
timestamps and preserved both the new contents and the symlink. A second
case verified creation through a relative target containing `..`. These
host checks disabled leak detection. The harness sources used for the host
run are under `build/m41c-fresh-touch-host/` and
`build/m41c-fresh-diff-host/`.

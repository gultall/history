# M41d installed Terminal qualification

The production image was built from the implementation in
`33d8599c42f7595b7610936b8b48fd84f523dae1` on accepted M41c
`20dd10322046473d211d1ae68470c67aa59dba68`. QEMU 11.1.3 ran the
disposable installed image under KVM with four vCPUs and 1 GiB. The runner
used the enrolled data partition in the existing M40a boot candidate.
Bison 3.8.2 generated the One True Awk parser and printed the vendored
grammar's shift/reduce and reduce/reduce conflict counts.

```sh
export PONDEROSA_MESON=/tmp/ponderosa-m41c-review-meson/bin/meson
export PYTHONPATH=/tmp/ponderosa-m41c-review-meson
export SOURCE_DATE_EPOCH=1797120000
python3 tools/ponderosa.py build --system --system-image build/m41d-candidate-system.img
python3 tools/qualify_m41d.py build/m41d-candidate-system.img \
    build/m40a-vm004-boot-candidate/boot.img \
    build/m41d-candidate-installed --build-date 2026.12.13 --accel kvm
just fmt
just lint
cargo test -p ponderosa-core
PYTHONPATH=tools python3 -m unittest test_command_metadata test_version test_ponderosa
sha256sum -c qualification/evidence/m41d/images.sha256
```

All 80 batch cases passed. The guest transformed and summarized text,
ran xargs from find, round-tripped a unified patch with ACL preservation,
and exchanged gzip-compressed ustar data with matching SHA-256 checksums.
It also rejected nonmatching hunks, unsafe archive paths, invalid archive
checksums, existing extraction paths, corrupt or truncated gzip members,
and overflowing expressions. The hosted POSIX probe and tee pipeline
passed. All eight embedded manuals opened in Terminal. Live input
through sed produced the expected transformed line.

The splash pixel check accepted M41d and rejected the M41c label and the
wrong build date. The installed version and license notices matched their
source files byte for byte. Both fetch and /sys/summary reported kernel
release 0.41.4. The production build, formatting check, configured Clippy
matrix, 100 core tests and 45 Python tests passed. One core fixture was
ignored by its existing hardware-capture annotation. Thirteen host expr
cases passed AddressSanitizer and UndefinedBehaviorSanitizer with leak
checking disabled under the sandbox.

The first guest run stopped before the batch because the qualification
script used unsupported stdout append syntax. With that fixture corrected,
the older image exposed three expr failures in derived comparisons,
logical zero and integer overflow. The final image passed the same cases.
Physical ThinkPad hardware was unavailable for this run.

[Guest outputs and statuses](terminal.json) · [Image fingerprints](images.sha256)

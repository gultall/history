# M41b corrective qualification (R41B-18..19)

The corrected production image `build/m41b-fixup6-system.img` was built from runtime commit `5aab854877c082d802bd6821256bb567c8f6f648` (SHA-256 `34af73ec76d3ecbe32eb09565c39a0c2d64952c442511f1ed75d37c925c6a125`).

```sh
just fmt
cargo test -q -p ponderosa-core
PYTHONPATH=tools python3 -m unittest test_command_metadata test_version test_qualify_boot_time
clang++ -std=c++23 -O2 -Wall -Wextra -Werror -fsanitize=address,undefined -pthread \
    -Ivendor/mlibc/subprojects/frigg/include tools/hosted_runtime_test.cpp -o /tmp/hosted_runtime_test
ASAN_OPTIONS=detect_leaks=0 /tmp/hosted_runtime_test
clang++ -std=c++23 -O2 -Wall -Wextra -Werror -fsanitize=address,undefined \
    -Ivendor/mlibc/subprojects/frigg/include \
    -idirafter vendor/mlibc/options/ansi/include \
    -idirafter vendor/mlibc/options/posix/include \
    -idirafter vendor/mlibc/options/internal/include \
    tools/hosted_memstream_prod_test.cpp -o /tmp/hosted_memstream_prod_test
ASAN_OPTIONS=detect_leaks=0 /tmp/hosted_memstream_prod_test
PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh python3 tools/ponderosa.py build --system \
    --system-image build/m41b-fixup6-system.img
python3 tools/qualify_m41b.py build/m41b-fixup6-system.img \
    build/m40a-vm004-boot-candidate/boot.img build/m41b-fixup6-installed \
    --build-date 2026.12.10 --accel kvm --regressions \
    --virtiofsd /usr/libexec/virtiofsd
python3 tools/qualify_boot_time.py \
    build/m41b-dev/boot-inputs/reference/boot.img \
    build/m41b-fixup6-boot-candidate/boot.img build/m41b-fixup6-timing \
    --reference-commit 3aef17161987548c603f9e72d121e6f14748e27f \
    --candidate-commit 5aab854877c082d802bd6821256bb567c8f6f648 --accel kvm
```

- **Host checks:** `just fmt`, 100 `ponderosa-core` tests (1 ignored), 19 Python tests, Clang C++23 ASan/UBSan `tools/hosted_runtime_test.cpp`, and the production-backed `tools/hosted_memstream_prod_test.cpp` (extended for R41B-18 published length `min(extent, pos)` on flush and close with preserved extent and NUL termination, seek-past-end deferred extension, and R41B-19 `EINVAL`/`EOVERFLOW` rejection with preserved position for every seek origin) all passed.
- **Installed 4-vCPU KVM qualification:** Passed all M41b POSIX tests plus new production regressions for R41B-18 (edit inside `spruce` -> `spX` at position 3 publishing length 3 on flush and close while preserving the 6-byte extent for later `SEEK_END` -> `spXuce`, plus seek-past-end deferred growth), R41B-19 (negative seeks via `SEEK_CUR`, `SEEK_END`, and `SEEK_SET` returning `-1`/`EINVAL` and preserving position 3, plus `EOVERFLOW` and subsequent write), and `fputc`/`putc` unsigned-byte return value, along with all prior R41B-01..17 and R41A-RET-01..03 guest regressions, virtio-fs host timestamps, M41a regressions (`mlibc_probe`, `tls_probe`, `mlibc_copy`, `man --plain`), splash **Build M41b (2026.12.10)**, and `fetch`/`/sys/summary` **0.41.2**. [Guest witnesses](guest-witnesses.json) · [Splash](splash-version.png) · [Fetch](fetch.txt) · [System summary](sys-summary.json)
- **Unaffected checks:** Kernel, native process/pipe/VFS dispatch, syscall ABI, and C/Rust SDK wrappers were unchanged in this corrective increment; prior `qualify_m12a.py` and full-matrix `just lint` evidence remains applicable.
- **Boot-time qualification:** 5 interleaved KVM boots per image (QEMU 11.1.3, OVMF, 4 vCPUs, 1 GiB, fresh snapshots, identical enrolled data). Accepted M41a median **9,371.72 ms**, corrected M41b median **9,350.07 ms**, delta **−21.65 ms (−0.23%)**, `within_threshold`. [Image SHA-256](images.sha256) · [Boot summary](boot-summary.json) · [Individual runs](boot-runs.tar.gz)

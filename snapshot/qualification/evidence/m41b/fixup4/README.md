# M41b corrective qualification (R41B-12..15)

The corrected production image `build/m41b-fixup4-system.img` was built from runtime commit `2fa2641acca3808a7e4016685df51dbf23b923e0` (SHA-256 `a87143227e980df767a8cd52a4cee7c96e870dd746a0e40e8fa485f6cf51e2e3`).

```sh
just fmt
cargo test -q -p ponderosa-core
PYTHONPATH=tools python3 -m unittest test_command_metadata test_version test_qualify_boot_time
clang++ -std=c++23 -O2 -Wall -Wextra -Werror -fsanitize=address,undefined -pthread \
    -Ivendor/mlibc/subprojects/frigg/include tools/hosted_runtime_test.cpp -o /tmp/hosted_runtime_test
ASAN_OPTIONS=detect_leaks=0 /tmp/hosted_runtime_test
PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh python3 tools/ponderosa.py build --system \
    --system-image build/m41b-fixup4-system.img
python3 tools/qualify_m41b.py build/m41b-fixup4-system.img \
    build/m40a-vm004-boot-candidate/boot.img build/m41b-fixup4-installed \
    --build-date 2026.12.10 --accel kvm --regressions \
    --virtiofsd /usr/libexec/virtiofsd
python3 tools/qualify_boot_time.py \
    build/m41b-dev/boot-inputs/reference/boot.img \
    build/m41b-fixup4-boot-candidate/boot.img build/m41b-fixup4-timing \
    --reference-commit 3aef17161987548c603f9e72d121e6f14748e27f \
    --candidate-commit 2fa2641acca3808a7e4016685df51dbf23b923e0 --accel kvm
```

- **Host checks:** `just fmt`, 100 `ponderosa-core` tests (1 ignored), 19 Python tests, and Clang C++23 ASan/UBSan `tools/hosted_runtime_test.cpp` (including new R41B-14 first-allocation failure/retry/close boundary checks and R41B-15 post-construction global registration stress test) all passed.
- **Installed 4-vCPU KVM qualification:** Passed all M41b POSIX tests plus new production regressions for R41B-12 (immediate unbuffered/line-buffered/overflowed-full-buffered `fprintf`, `fwrite`, and `dprintf` EPIPE reporting plus final-flush `fflush`/`dprintf` EPIPE on a closed-reader pipe), R41B-13 (4-thread barrier-synchronized first `fprintf` and first `fgetc` across 8 fresh streams verifying byte orientation and exact byte counts), and R41B-15 (4 spawned child runs calling `exit(0)` -> `flush_all_files()` while worker threads actively open and close `fopen` and `fmemopen` streams), along with all prior R41B-01..11 and R41A-RET-01..03 guest regressions, virtio-fs host timestamps, M41a regressions (`mlibc_probe`, `tls_probe`, `mlibc_copy`, `man --plain`), splash **Build M41b (2026.12.10)**, and `fetch`/`/sys/summary` **0.41.2**. [Guest witnesses](guest-witnesses.json) · [Splash](splash-version.png) · [Fetch](fetch.txt) · [System summary](sys-summary.json)
- **Unaffected checks:** Kernel, native process/pipe/VFS dispatch, syscall ABI, and C/Rust SDK wrappers were unchanged in this corrective increment; prior `qualify_m12a.py` and full-matrix `just lint` evidence remains applicable.
- **Boot-time qualification:** 5 interleaved KVM boots per image (QEMU 11.1.3, OVMF, 4 vCPUs, 1 GiB, fresh snapshots, identical enrolled data). Accepted M41a median **9,375.61 ms**, corrected M41b median **9,340.77 ms**, delta **−34.84 ms (−0.37%)**, `within_threshold`. [Image SHA-256](images.sha256) · [Boot summary](boot-summary.json) · [Individual runs](boot-runs.tar.gz)

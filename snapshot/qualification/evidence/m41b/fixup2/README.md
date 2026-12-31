# M41b corrective qualification (R41B-07..09)

The corrected production image `build/m41b-fixup2-system.img` was built from runtime commit `85d10c7b9a69cbcc1f50bfeb3d66b6010cba19b8` (SHA-256 `9c27b4fd4c4759640fcdadd7b77c00c9aad85fead1808b175c8594f5fc6765fe`).

```sh
PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh just fmt
PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh just lint
cargo test -q -p ponderosa-core
PYTHONPATH=tools python3 -m unittest test_command_metadata test_version test_qualify_boot_time
clang++ -std=c++23 -O2 -Wall -Wextra -Werror -fsanitize=address,undefined -pthread \
    -Ivendor/mlibc/subprojects/frigg/include tools/hosted_runtime_test.cpp -o /tmp/hosted_runtime_test
ASAN_OPTIONS=detect_leaks=0 /tmp/hosted_runtime_test
PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh python3 tools/ponderosa.py build --system \
    --system-image build/m41b-fixup2-system.img
python3 tools/qualify_m41b.py build/m41b-fixup2-system.img \
    build/m40a-vm004-boot-candidate/boot.img build/m41b-fixup2-installed \
    --build-date 2026.12.10 --accel kvm --regressions \
    --virtiofsd /usr/libexec/virtiofsd
PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh python3 tools/qualify_m12a.py --cpus 4 --ram 512
python3 tools/qualify_boot_time.py \
    build/m41b-dev/boot-inputs/reference/boot.img \
    build/m41b-fixup2-boot-candidate/boot.img build/m41b-fixup2-timing \
    --reference-commit 3aef17161987548c603f9e72d121e6f14748e27f \
    --candidate-commit 85d10c7b9a69cbcc1f50bfeb3d66b6010cba19b8 --accel kvm
```

- **Host checks:** `just fmt`, full configured `just lint` (all payloads, core, and kernel feature profiles), 100 `ponderosa-core` tests (1 ignored), 19 Python tests, and Clang C++23 ASan/UBSan `tools/hosted_runtime_test.cpp` (including the new multithreaded concurrent `fflush(NULL)` vs stream create/close pin-protocol stress test) all passed.
- **Installed 4-vCPU KVM qualification:** Passed all M41b POSIX tests plus regressions for R41B-07 (explicit `futimens` on direct open, Terminal-redirected stdout, and `dup(STDOUT_FILENO)` of an Alice-owned ext4 file; `EOPNOTSUPP` on pipes; `EACCES` on direct and captured/duplicated attenuated handles lacking `FS_METADATA`), R41B-08 (buffered short `fread` with single- and multi-byte `ungetc` pushback at EOF preserving the delivered prefix, setting EOF, and keeping error clear), R41B-09 (concurrent pthreads calling `fflush(NULL)` against `fopen`/`fwrite`/`fclose` and `fmemopen`/`fclose` churn with verified output bytes), prior R41B-01..05 and R41A-RET-01..03 guest regressions, virtio-fs host timestamps, M41a regressions (`mlibc_probe`, `tls_probe`, `mlibc_copy`, `man --plain`), splash **Build M41b (2026.12.10)**, and `fetch`/`/sys/summary` **0.41.2**. [Guest witnesses](guest-witnesses.json) · [Splash](splash-version.png) · [Fetch](fetch.txt) · [System summary](sys-summary.json)
- **Native process/pipe regression:** 4-vCPU 512 MiB KVM `tools/qualify_m12a.py` passed (guest exit 33, commit `85d10c7b9a69cbcc1f50bfeb3d66b6010cba19b8`).
- **Boot-time qualification:** 5 interleaved KVM boots per image (QEMU 11.1.3, OVMF, 4 vCPUs, 1 GiB, fresh snapshots, identical enrolled data). Accepted M41a median **9,348.31 ms**, corrected M41b median **9,339.97 ms**, delta **−8.34 ms (−0.09%)**, `within_threshold`. [Image SHA-256](images.sha256) · [Boot summary](boot-summary.json) · [Individual runs](boot-runs.tar.gz)

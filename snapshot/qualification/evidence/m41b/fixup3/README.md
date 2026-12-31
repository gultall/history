# M41b corrective qualification (R41B-09..11)

The corrected production image `build/m41b-fixup3-system.img` was built from runtime commit `45f57f90e2b3cbb334553e638b363c3e78e797a6` (SHA-256 `2ac19b43491aa2986ff86a23a38916bf1509c11392c24e049aa6ab3a25bf5b30`).

```sh
just fmt
PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh just lint
cargo test -q -p ponderosa-core
PYTHONPATH=tools python3 -m unittest test_command_metadata test_version test_qualify_boot_time
clang++ -std=c++23 -O2 -Wall -Wextra -Werror -fsanitize=address,undefined -pthread \
    -Ivendor/mlibc/subprojects/frigg/include tools/hosted_runtime_test.cpp -o /tmp/hosted_runtime_test
ASAN_OPTIONS=detect_leaks=0 /tmp/hosted_runtime_test
PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh python3 tools/ponderosa.py build --system \
    --system-image build/m41b-fixup3-system.img
python3 tools/qualify_m41b.py build/m41b-fixup3-system.img \
    build/m40a-vm004-boot-candidate/boot.img build/m41b-fixup3-installed \
    --build-date 2026.12.10 --accel kvm --regressions \
    --virtiofsd /usr/libexec/virtiofsd
PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh python3 tools/qualify_m12a.py --cpus 4 --ram 512
python3 tools/qualify_boot_time.py \
    build/m41b-dev/boot-inputs/reference/boot.img \
    build/m41b-fixup3-boot-candidate/boot.img build/m41b-fixup3-timing \
    --reference-commit 3aef17161987548c603f9e72d121e6f14748e27f \
    --candidate-commit 45f57f90e2b3cbb334553e638b363c3e78e797a6 --accel kvm
```

- **Host checks:** `just fmt`, full configured `just lint` (all payloads, core, and all 16 kernel feature profiles), 100 `ponderosa-core` tests (1 ignored), 19 Python tests, and Clang C++23 ASan/UBSan `tools/hosted_runtime_test.cpp` all passed.
- **Installed 4-vCPU KVM qualification:** Passed all M41b POSIX tests plus new production regressions for R41B-10 (raw call 66 `ponderosa_fs_set_times` and raw call 31 `ponderosa_fs_stat` on a captured pipe `HOSTED_STREAM` handle returning `-EOPNOTSUPP`, and on an attenuated regular-file `HOSTED_STREAM` handle returning `-EACCES`, alongside hosted `futimens`), R41B-11 (binary `ungetc` at EOF for bytes `0`, `65`, `127`, `128`, `254`, and `255` returning the unsigned byte value and never `EOF`, plus `ungetc(EOF)` and 8-byte pushback capacity boundary), and R41B-09 (concurrent `fflush(NULL)` against `dprintf` on regular ext4 and pipe descriptors verifying every formatted line is delivered once in order, plus `dprintf` on a read-only fd returning `EBADF`), along with prior R41B-01..08 and R41A-RET-01..03 guest regressions, virtio-fs host timestamps, M41a regressions (`mlibc_probe`, `tls_probe`, `mlibc_copy`, `man --plain`), splash **Build M41b (2026.12.10)**, and `fetch`/`/sys/summary` **0.41.2**. [Guest witnesses](guest-witnesses.json) · [Splash](splash-version.png) · [Fetch](fetch.txt) · [System summary](sys-summary.json)
- **Native process/pipe regression:** 4-vCPU 512 MiB KVM `tools/qualify_m12a.py` passed (guest exit 33, commit `45f57f90e2b3cbb334553e638b363c3e78e797a6`).
- **Boot-time qualification:** 5 interleaved KVM boots per image (QEMU 11.1.3, OVMF, 4 vCPUs, 1 GiB, fresh snapshots, identical enrolled data). Accepted M41a median **9,333.98 ms**, corrected M41b median **9,338.23 ms**, delta **+4.25 ms (+0.05%)**, `within_threshold`. [Image SHA-256](images.sha256) · [Boot summary](boot-summary.json) · [Individual runs](boot-runs.tar.gz)

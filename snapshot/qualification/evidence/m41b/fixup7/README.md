# M41b corrective qualification (R41B-20..21)

The corrected production image `build/m41b-fixup7-system.img` was built under `umask 0022` from runtime commit `6a0589ab2a4911529c7c472b8c5ed4a5124d4251` (SHA-256 `33e3b54a9f8a5d4d92919d10c5afdd58b38cc9092134086bb9f8f15087aadf71`). A second image built under `umask 0000` (`build/m41b-fixup7-umask0000-system.img`) produced byte-identical `/ponderosa.install` (`b0e47be111da09487feb9bcf04e9dda3c0fc66f4c7b4d5da76d2c229e4e1e0c4`) and `/usr/lib/bitblast/data.tar` (`eb04cf0f55853e7cd18cbde6f79635068d7412f41a2aa0b37a320e301686e130`) archives and identical directory modes and `trusted.ponderosa.acl` xattrs (`0755`, Owner `0x0f`, Everyone `0x0d` on `/`, `/etc`, `/bin`, `/usr`, `/usr/libexec`, `/usr/lib/bitblast`, `/data`, `/data/home`; preserved overrides `01777` on `/.trash` and `/data/.trash`, `0777` Everyone `0x0f` on `/data/shared`, and `0700` Everyone `0x00` on `/data/state` and `/data/lost+found`).

```sh
just fmt
cargo test -q -p ponderosa-core
PYTHONPATH=tools python3 -m unittest test_command_metadata test_version test_qualify_boot_time test_ponderosa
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
umask 0022 && PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh python3 tools/ponderosa.py build --system \
    --system-image build/m41b-fixup7-system.img
umask 0000 && PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh python3 tools/ponderosa.py build --system \
    --system-image build/m41b-fixup7-umask0000-system.img
python3 tools/qualify_m41b.py build/m41b-fixup7-system.img \
    build/m40a-vm004-boot-candidate/boot.img build/m41b-fixup7-installed \
    --build-date 2026.12.10 --accel kvm --regressions \
    --virtiofsd /usr/libexec/virtiofsd
python3 tools/qualify_boot_time.py \
    build/m41b-dev/boot-inputs/reference/boot.img \
    build/m41b-fixup7-boot-candidate/boot.img build/m41b-fixup7-timing \
    --reference-commit 3aef17161987548c603f9e72d121e6f14748e27f \
    --candidate-commit 6a0589ab2a4911529c7c472b8c5ed4a5124d4251 --accel kvm
```

- **Host checks:** `just fmt`, 100 `ponderosa-core` tests (1 ignored), 48 Python tests (including new `SystemStagingPermissionsTests` across umasks `0000`, `0022`, and `0077`), Clang C++23 ASan/UBSan `tools/hosted_runtime_test.cpp`, and production-backed `tools/hosted_memstream_prod_test.cpp` (extended for R41B-20 all-stream flush selection on `open_memstream`) all passed.
- **Installed 4-vCPU KVM qualification:** Passed all M41b POSIX tests plus new production regressions for R41B-20 (`fflush(NULL)` and `fflush_unlocked(NULL)` publishing `open_memstream` before first write, on initial write `"willow"` -> size 6, and after interior edit/seek -> `"wix"` size 3 and `"wixlow"` size 6) and R41B-21 (protected `/etc` write opens rejected with `EACCES` under shipped `0755` / Everyone `0x0d` policy, and writable owned `.` directory write opens rejected with `EISDIR`), along with all prior R41B-01..19 and R41A-RET-01..03 guest regressions, virtio-fs host timestamps, M41a regressions (`mlibc_probe`, `tls_probe`, `mlibc_copy`, `man --plain`), splash **Build M41b (2026.12.10)**, and `fetch`/`/sys/summary` **0.41.2**. [Guest witnesses](guest-witnesses.json) · [Splash](splash-version.png) · [Fetch](fetch.txt) · [System summary](sys-summary.json)
- **Unaffected checks:** Kernel, native process/pipe/VFS dispatch, syscall ABI, and C/Rust SDK wrappers were unchanged in this corrective increment; prior `qualify_m12a.py` and full-matrix `just lint` evidence remains applicable.
- **Boot-time qualification:** 5 interleaved KVM boots per image (QEMU 11.1.3, OVMF, 4 vCPUs, 1 GiB, fresh snapshots, identical enrolled data). Accepted M41a median **9,383.46 ms**, corrected M41b median **9,392.05 ms**, delta **+8.59 ms (+0.09%)**, `within_threshold`. [Image SHA-256](images.sha256) · [Boot summary](boot-summary.json) · [Individual runs](boot-runs.tar.gz)

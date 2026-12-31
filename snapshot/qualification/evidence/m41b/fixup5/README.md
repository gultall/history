# M41b corrective qualification (R41B-16..17)

The corrected production image `build/m41b-fixup5-system.img` was built from runtime commit `3c13ad0547e2446dd4776455ca565c59be6d2d9b` (SHA-256 `e65136ef4de65f6f4b9cdaa1557027cfac5e07dcc1b009411c33ff225fd66ee2`).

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
    --system-image build/m41b-fixup5-system.img
python3 tools/qualify_m41b.py build/m41b-fixup5-system.img \
    build/m40a-vm004-boot-candidate/boot.img build/m41b-fixup5-installed \
    --build-date 2026.12.10 --accel kvm --regressions \
    --virtiofsd /usr/libexec/virtiofsd
python3 tools/qualify_boot_time.py \
    build/m41b-dev/boot-inputs/reference/boot.img \
    build/m41b-fixup5-boot-candidate/boot.img build/m41b-fixup5-timing \
    --reference-commit 3aef17161987548c603f9e72d121e6f14748e27f \
    --candidate-commit 3c13ad0547e2446dd4776455ca565c59be6d2d9b --accel kvm
```

- **Host checks:** `just fmt`, 100 `ponderosa-core` tests (1 ignored), 19 Python tests, Clang C++23 ASan/UBSan `tools/hosted_runtime_test.cpp`, and the new production-backed `tools/hosted_memstream_prod_test.cpp` (directly compiling shipping `file-io.hpp`, `posix-file-io.hpp`, `posix-file-io.cpp`, and `frg::vector::try_resize` against a fault-injecting `MemoryAllocator` at both FILE and backing-buffer allocation boundaries for `fmemopen` and `open_memstream`, verifying `ENOMEM`, zero leaks, zero premature global registrations, growth failure handling, and subsequent retry/close) all passed.
- **Installed 4-vCPU KVM qualification:** Passed all M41b POSIX tests plus new production regressions for R41B-16 (successful `fputws` on a live pipe with empty and non-empty wide strings delivering exact bytes, and failed `fputws` and `fwprintf` on separate unbuffered streams over a closed-reader pipe both returning `< 0` with `errno == EPIPE` and `ferror != 0`) and R41B-17 (library-owned `fmemopen(NULL, 32, "w+")`, `fmemopen(NULL, 32, "a+")`, and `open_memstream` open/write/read/flush/close), along with all prior R41B-01..15 and R41A-RET-01..03 guest regressions, virtio-fs host timestamps, M41a regressions (`mlibc_probe`, `tls_probe`, `mlibc_copy`, `man --plain`), splash **Build M41b (2026.12.10)**, and `fetch`/`/sys/summary` **0.41.2**. [Guest witnesses](guest-witnesses.json) · [Splash](splash-version.png) · [Fetch](fetch.txt) · [System summary](sys-summary.json)
- **Unaffected checks:** Kernel, native process/pipe/VFS dispatch, syscall ABI, and C/Rust SDK wrappers were unchanged in this corrective increment; prior `qualify_m12a.py` and full-matrix `just lint` evidence remains applicable.
- **Boot-time qualification:** 5 interleaved KVM boots per image (QEMU 11.1.3, OVMF, 4 vCPUs, 1 GiB, fresh snapshots, identical enrolled data). Accepted M41a median **9,323.95 ms**, corrected M41b median **9,327.58 ms**, delta **+3.63 ms (+0.04%)**, `within_threshold`. [Image SHA-256](images.sha256) · [Boot summary](boot-summary.json) · [Individual runs](boot-runs.tar.gz)

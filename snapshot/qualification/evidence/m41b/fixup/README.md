# M41b corrective qualification (R41B-01..06, R41A-RET-01..04)

The corrected production image `build/m41b-fixup-system.img` was built from runtime commit `b3377ffd9028d6d1334daddc7bf5ace437149b88` (SHA-256 `d998f388fae8ce523b09e359f1e3f9c768b1f7355f2ead53e843f1834876efd1`).

```sh
PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh just fmt
PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh just lint
cargo test -q -p ponderosa-core
PYTHONPATH=tools python3 -m unittest test_command_metadata test_version test_qualify_boot_time
clang++ -std=c++23 -Wall -Wextra -Werror -fsanitize=address,undefined \
    -Ivendor/mlibc/subprojects/frigg/include tools/hosted_runtime_test.cpp -o build/hosted_runtime_test
./build/hosted_runtime_test
PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh python3 tools/ponderosa.py build --system \
    --system-image build/m41b-fixup-system.img
python3 tools/qualify_m41b.py build/m41b-fixup-system.img \
    build/m40a-vm004-boot-candidate/boot.img build/m41b-fixup-installed \
    --build-date 2026.12.09 --accel kvm --regressions \
    --virtiofsd /usr/libexec/virtiofsd
PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh python3 tools/qualify_m12a.py --cpus 4 --ram 512
python3 tools/qualify_boot_time.py \
    build/m41b-dev/boot-inputs/reference/boot.img \
    build/m41b-fixup-boot-candidate/boot.img build/m41b-fixup-timing \
    --reference-commit 3aef17161987548c603f9e72d121e6f14748e27f \
    --candidate-commit b3377ffd9028d6d1334daddc7bf5ace437149b88 --accel kvm
```

- **Host checks:** `just fmt`, full configured `just lint` (all payloads, core, and kernel feature profiles), 100 `ponderosa-core` tests (1 ignored), 19 Python tests, and ASan/UBSan `tools/hosted_runtime_test.cpp` (aligned slab allocation up to 1 MiB, `allocateTcb` overflow and 5-boundary fault injection, PID/TID rollover and failed-reservation recovery) all passed.
- **Installed 4-vCPU KVM qualification:** Passed all M41b POSIX tests plus regressions for R41B-01 (TLS destructor clear-before-call & re-registration), R41B-02 (redirected regular-file `fstat`/`SEEK_END` matching path `stat`, duplicated fds, and attenuated `READ`-only `EACCES`), R41B-03 (`PTHREAD_PROCESS_SHARED` rejected with `ENOTSUP`), R41B-04 (`open("/etc", O_RDONLY)` usable by `fstat`/`fdopendir` while write opens return `EISDIR`), R41B-05 (`INT64_MIN` timestamp `EINVAL`), R41A-RET-01 (`fseek(..., 0, SEEK_CUR)` after `ungetc`), R41A-RET-02 (`fflush(NULL)` and `fflush(stream)` `EOF` + `EPIPE`), R41A-RET-03 (`posix_memalign`/`aligned_alloc` at 64 KiB, 256 KiB, 512 KiB), virtio-fs host timestamps, M41a regressions (`mlibc_probe`, `tls_probe`, `mlibc_copy`, `man --plain`), splash **Build M41b (2026.12.09)**, and `fetch`/`/sys/summary` **0.41.2**. [Guest witnesses](guest-witnesses.json) · [Splash](splash-version.png) · [Fetch](fetch.txt) · [System summary](sys-summary.json)
- **Native process/pipe regression:** 4-vCPU 512 MiB KVM `tools/qualify_m12a.py` passed (guest exit 33).
- **Boot-time qualification:** 5 interleaved KVM boots per image (QEMU 11.1.3, OVMF, 4 vCPUs, 1 GiB, fresh snapshots, identical enrolled data). Accepted M41a median **9,363.45 ms**, corrected M41b median **9,342.40 ms**, delta **−21.06 ms (−0.22%)**, `within_threshold`. [Image SHA-256](images.sha256) · [Boot summary](boot-summary.json) · [Individual runs](boot-runs.tar.gz)

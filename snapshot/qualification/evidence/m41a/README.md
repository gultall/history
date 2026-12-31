# M41a qualification evidence

Runtime source `e771d9ec2222d83df3592b2e0993cd99de72bca4`.
Accepted reference `0fa6525c9c415cedb15cd86915104784d42bc3a2`.

The production build used Meson 1.9.2, Ninja and Clang 23.1.6. It
set `PONDEROSA_M31F_TESTS=1` for the existing C and Rust SDK regression.
The standalone `mlibc` action reused the installed sysroot in the warm
build. A clean source copy produced the same archive, CRT object and
headers. [Host checks](host-checks.log.gz) · [Sysroot digests](sysroot.sha256)

```sh
PONDEROSA_M31F_TESTS=1 python3 tools/ponderosa.py build --system \
    --system-image build/m41a-dev/candidate-final.img
python3 tools/qualify_m41a.py build/m41a-dev/candidate-final.img \
    build/m41a-dev/installed-final --enrolled build/m40a-vm004-boot-candidate/boot.img \
    --native-sdk --build-date 2026.12.09 --accel kvm
python3 tools/qualify_m41a.py build/m41a-dev/candidate-final.img \
    build/m41a-dev/recovery-final --accel kvm
```

The installed driver signed in, ran both hosted programs in Terminal
and read back files written by the guest. The packaged ELF files
matched the checked build artifacts. The 16,708-byte copy matched its
input. The C and Rust SDK probes both returned their pass markers.
[Witnesses](guest-witnesses.txt) · [Installed serial](installed-serial.log.gz) ·
[Recovery serial](recovery-serial.log.gz) · [Images and executables](images.sha256)

[Versioned splash](splash-version.png) · [Fetch](fetch.txt) ·
[Kernel summary](sys-summary.json) · [Hosted runtime manual](mlibc-probe-man.txt) ·
[Hosted copy manual](mlibc-copy-man.txt)

The first reference build was nested under the active checkout. Cargo
combined both configuration files, passed the linker script twice and
produced an invalid reference with a zero-length mapped kernel image.
The corrected reference build used the same accepted commit in a
separate directory outside the workspace and used the same enrolled
data bytes as the candidate. The first comparison is retained as an
invalid trial. [Duplicate linker flags](invalid-reference-link-flags.json) ·
[Invalid trial summary](invalid-reference-summary.json) ·
[Invalid trial attempts](invalid-reference-boot-runs.tar.gz)

The corrected comparison used five successful attempts per image.
Each attempt used an independent QEMU snapshot and recorded vCPU start,
kernel entry and graphical sign-in readiness. The summary includes boot
and enrolled image identities through the digests above.
[Configuration, medians and verdict](boot-summary.json) ·
[Individual timings, commands and guest serial output](boot-runs.tar.gz)

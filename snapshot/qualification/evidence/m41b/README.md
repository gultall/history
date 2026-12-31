# M41b implementation qualification

The production image was built from runtime commit `33a8872902c8c6316e3bd7bdaa9c2743ef2750ee`. Its SHA-256 was `20fa725641dbcd6e3becb74a5393b2807bc6d954e5b26dddd76a568af295d611`.

```sh
PONDEROSA_MESON=/tmp/ponderosa-m41a-meson.sh just build-system
python3 tools/qualify_m41b.py build/ponderosa-system.img \
    build/m40a-vm004-boot-candidate/boot.img build/m41b-dev/installed-final \
    --build-date 2026.12.09 --accel kvm --regressions \
    --virtiofsd /usr/libexec/virtiofsd
```

The installed four-vCPU KVM guest ran `/tests/mlibc_posix_probe` through Terminal. It verified managed pthreads and TLS, mutexes, conditions and futex deadlines, directory traversal and metadata, timestamp updates on ext4 and ramfs, shared descriptor offsets, pipe EOF, spawn actions and close-on-exec, `waitpid` including WNOHANG, `popen` in both directions, `system`, and ENOSYS for `fork` and sockets. The virtio-fs probe confirmed exact timestamp values in guest stat output and on the exported host file. Regression checks verified the M41a hosted C and native TLS probes, a byte-identical hosted pipeline, and the embedded manual. [Guest witnesses](guest-witnesses.json) · [Guest serial](installed-serial.log.gz) · [Probe manual](posix-probe-man.txt)

The packaged version and kernel splash identify `Milestone 41b`. The rendered splash was checked against the build date `2026.12.09`. Both `fetch` and `/sys/summary` reported `0.41.2`. [Splash](splash-version.png) · [Fetch](fetch.txt) · [System summary](sys-summary.json)

```sh
python3 tools/qualify_m12a.py --cpus 1 --ram 512 --no-build
python3 tools/qualify_m12a.py --cpus 4 --ram 512 --no-build
```

The native process fixture verified spawn, capability grants, wait ordering, rollback, pipes, shebang launch and console job admission. An earlier one-vCPU invocation with the recipe's default 128 MiB timed out after 120 seconds. Its serial log stopped in firmware before any kernel marker. The 512 MiB runs used the same fixture image. [One vCPU](native-process-1cpu.json) · [Four vCPUs](native-process-4cpu.json) · [128 MiB attempt](native-process-128m-timeout.json)

```sh
python3 tools/qualify_boot_time.py \
    build/m41b-dev/boot-inputs/reference/boot.img \
    build/m41b-dev/boot-final-input/boot.img build/m41b-dev/boot-final-timing \
    --reference-commit 3aef17161987548c603f9e72d121e6f14748e27f \
    --candidate-commit 33a8872902c8c6316e3bd7bdaa9c2743ef2750ee --accel kvm
```

Both boot images used enrolled data with SHA-256 `addc5bca5e50dc037795a1195518b1bfe3d8fa59bc30c1d4307ddc54dc653922`. [Final timing summary](boot-summary.json) · [Per-run commands, timings and serial](boot-runs.tar.gz)

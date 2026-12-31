# M42b follow-up performance evidence

[Raw trials](raw-trials.tar.gz) retain the historical measurements behind the
[ext4 I/O report](../../../../docs/EXT4-IO.md) and
[launch and boot reassessment](../../../../docs/M42b-REASSESSMENT.md). They
include individual samples, guest transcripts, QMP block counts and service
times, workload results, timing and capture settings, and available source,
system and enrolled image identities. The styled-preview runs include the
source Markdown, fixture settings, pixel witnesses and timings. The archive
also has the six Linux serial logs, the original C workload and QEMU driver.
[Additional image identities](image-identities.txt) cover inputs whose hashes
were outside the profiler metadata. [Checksums](SHA256SUMS) cover both files.

Extract the archive into an empty directory and run
`just profile-m42b-report PATH/COHORT` from the repository to recompute the
results. The main cohorts and corresponding profiler options are below. Use
the source and enrollment named in each cohort's `metadata.json`. The
per-trial `timing.json` files retain the QEMU command and effective block-device
configuration. The face runs use `just qualify-m40f-faces` with the matching
system and manual enrollment. These historical results keep their original
source identity.

| Cohort directory | Options |
| --- | --- |
| `ext4-committed-bench`, `durable-before`, `durable-after` | `--mode bench --suite io --runs 3` |
| `editor-fonts-before`, `editor-fonts-after` | `--mode launch --trace --runs 3` |
| `boot-before-fresh`, `boot-after-fresh`, `boot-before-provisioned`, `boot-after-provisioned` | `--mode boot --raw-boot --runs 3` |
| `overlap-launch` | `--mode launch --trace --runs 1` |
| `overlap-workloads` | `--mode bench --suite both --runs 1` |

For fresh provisioning, start from the enrolled legacy disk. For the
provisioned comparison, use one copy of the persisted data partition after a
successful candidate boot and hold that data fixed across the two builds. Raw
boot trials start with a fresh private disk copy. All series leave host
filesystem caches intact.

## Linux control reproduction

Use Fedora's x86-64 7.3.8 kernel with ext4, virtio PCI, virtio-blk and devtmpfs
built in. The Linux workload mounts the third GPT partition and writes in
`/home/alice`. Supply the assembled `durable-before` boot disk retained by
the profiler, or regenerate the equivalent source and enrolled fixture.
Historical hashes are in [image-identities.txt](image-identities.txt).

From an empty working directory on Fedora, use absolute paths for
`ARCHIVE` and `PONDEROSA_SEED` and run the following. Select the recorded kernel
as the host kernel when using the archived driver, which picks
`/boot/vmlinuz-$(uname -r)`.

```sh
mkdir -p extracted build/m42b-durable-before build/m42b-durable-linux
tar -xzf "$ARCHIVE" -C extracted
cp --reflink=auto --sparse=always "$PONDEROSA_SEED" build/m42b-durable-before/boot.img
control=build/m42b-durable-linux
mkdir -p "$control"/initrd/{dev,proc,mnt,lib64}
cc -O2 extracted/linux/benchmark.c -o "$control/initrd/init"
cp -L /lib64/libc.so.6 /lib64/ld-linux-x86-64.so.2 "$control/initrd/lib64/"
(cd "$control/initrd" && find . -print0 | cpio --null -o -H newc) > "$control/initramfs"
bash extracted/linux/run.sh
```

The driver clones the seed per trial and keeps Linux's `data=ordered` and
`data=journal` results separate. Group the `IO ext4-durable-write` records by
size and access order within each log, take each group's median in nanoseconds,
then take the median across the three runs and divide by one million for
milliseconds. Each retained log ends with the workload's byte-verification
marker and Linux poweroff.

# M42e ThinkPad USB qualification, 2026-12-15

The founder supplied two photographs of Terminal on the designated ThinkPad
and confirmed both normal shutdowns and the removal and reinsertion of the
stick between boots. The reviewer transcribed the guest observations below.
The photographs remain with the review conversation.

The reviewer prepared `build/r42e3/thinkpad/boot.img` (SHA-256
`1e8904a11f9f5ec651e24b9aac9cf084215cb4604345d6a4b47b114113f9d38f`)
from the corrected production image at 1e39fc9d, with the installer marker
removed and the approved Linux partition in the enrolled data slot.
The fixture contained committed sequences 227–229 before first boot.
It required no power interruption on physical hardware.

## First boot

The first photograph shows the read-only system root at 1.338679 s,
`ext4: replayed committed transactions` at 2.242599 s and a read-write
mount of /data at 2.274608 s. The data PARTUUID on both boots was
`ARCHIVE-ID-059`.

The founder reported significantly faster redirection and copying, continued
desktop responsiveness and a passing comparison for the workload using
`strings /bin/ls >export42` and `cp export42 copy42`. These are qualitative
observations. The matched KVM trials supply the latency measurements.

## After shutdown, removal and reinsertion

The second photograph shows a read-only root and read-write data mount
without replay. In /data/home/alice, `cat marker42` returned `durable`
and `cmp export42 copy42 && echo PASS` printed `PASS`. The founder confirmed
that the final shutdown also completed normally.

Both photographs show these SHA-256 values. They match the three expected
4 KiB files filled respectively with A, B and C and the independent KVM
remount readback.

```text
6896d9ea3f73a4434f5832bc65714e7d066f177373f36f34dc8a6f735daa41b1  fs011-linux-0
725bcd6c66d02acf6ebeab9c92410e010ea22e336876256aaf05a211f4ce1902  fs011-linux-1
b23f99e1f653e62fa5bc14cc528a9ec3b6d11be482b2ee51b519d1d6ad8c5466  fs011-linux-2
```

Physical recovery and safe removal passed. Hot removal during active I/O
remains outside M42e.

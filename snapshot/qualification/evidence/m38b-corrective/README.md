# M38b corrective qualification

The runtime and qualification source is commit
`48ec0930a091e851b186da206a77f9e2fd798e31` on `milestone_38b_dev`.
The [original implementation qualification](../m38b/README.md) identifies
the reviewed images. The [independent reproduction](../m38b-review/damaged-history.json)
records the reviewed build's behavior on a damaged ring. This directory
records results for the rebuilt images. The kernel binary changes because
its trusted image table embeds the exact crashd ELF.

## Build and guest commands

```sh
python3 tools/ponderosa.py build --system --system-image build/m38b-corrective/production.img
PONDEROSA_M38B_TESTS=1 python3 tools/ponderosa.py build --system --system-image build/m38b-corrective/qualification.img
just qualify-m38b build/m38b-corrective/production.img build/m36b-verified-windows/boot.img build/m38b-corrective/version --accel kvm --version-only
just qualify-m38b build/m38b-corrective/qualification.img build/m36b-verified-windows/boot.img build/m38b-corrective/guest --accel kvm
```

The host ran Fedora 45 x86-64, rustc 1.99.0 and QEMU 11.1.3. The sandbox
hid `/dev/kvm`. The host read/write check succeeded and the guests ran with
KVM, four vCPUs, 1 GiB of RAM and an 800×600 display. A disposable copy
of the production live image also started crashd and reached graphical
desktop readiness.

## SHA-256 fingerprints

| Artifact | SHA-256 |
| --- | --- |
| Production system disk | `1975dcf2ee9739a8b0d53b269d97840fd1b03ab673c4868ce1d052b218fbe848` |
| Opt-in qualification disk | `5107c7820a72663278e18fe11020e6da18ed2bec2da3230c44a7950d57a9b95d` |
| Kernel ELF extracted from both EFI partitions | `3ea94aecd71f4516461e6775182758561de78584c18a202e30e058aa0cbd3cbf` |
| `/bin/init` from both roots | `a5d2560fce1ad271e001adbcc75bdbdbcf2729c53746fe1ea21693b0c8b684ea` |
| `/usr/libexec/crashd` from both roots | `552762ce874e60015270b12cebbe192da8d5713178493b88d3bcb6f3f1f133cf` |
| `/tests/m38b_probe` from the opt-in root | `b25ff1ab0d614b4b0a1934ea4741b81c353ca49f8f333e9967ea8c65e54bccf3` |
| Enrolled-data fixture disk | `18f1923148a7389d3364aed618859e785e284d2326da359e53b4fc81ae964246` |

The production root excludes the probe. Both packaged versions match
`config/version.jsonc` byte for byte. The installed production guest matched
the Milestone 38b splash glyphs, and [fetch](fetch.txt) and
[/sys/summary](summary.json) reported kernel release `0.38.2`.

## Host codec regression

The new delimiter-damage test failed against the reviewed header-only
parser. With the correction, three host tests passed. They cover interior
syntax damage, field and padding errors, escaped UTF-8, the maximum byte
path, and maximum counters.

```sh
out=build/m38b-corrective
rustc --edition=2024 --crate-type=rlib --crate-name ponderosa_syscall \
  payloads/lib/ponderosa.rs -o "$out/libponderosa_syscall.rlib"
rustc --edition=2024 --crate-type=rlib --crate-name ponderosa_settings \
  --extern ponderosa_syscall="$out/libponderosa_syscall.rlib" \
  payloads/lib/settings.rs -o "$out/libponderosa_settings.rlib"
rustc --edition=2024 --test -L dependency="$out" \
  --extern ponderosa_syscall="$out/libponderosa_syscall.rlib" \
  --extern ponderosa_settings="$out/libponderosa_settings.rlib" \
  payloads/crashd.rs -o "$out/codec"
"$out/codec"
```

## Installed runtime regression

The opt-in guest retired both fault probes and kept Terminal usable.
The records matched the packaged probe digest and the guest UTC anchor.
The ordinary account was denied history reads and the daemon ABI.
Administrator read the two records after a cold reboot and was denied
history rename. A byte comparison matched the original records, including
slot padding. The [saved readback](after-reboot.jsonl) omits padding.
An ordinary nonzero exit and native process termination added no records.
The [next append](next-boot.json) has a new boot ID. The
[wrapped snapshot](retention.json) held 64 contiguous sequences with
distinct boot/event pairs. Read-only `e2fsck -fn` passed on the healthy
data volume after shutdown.

The unavailable-binding guest observed fault completion for all 72 children.
It filled the queue, reported drops and storage failures through
[/sys/crashes](blocked-status.json), ran fetch, wrote a witness and shut down.

The damaged-history guest started from a disposable copy of the healthy
wrapped disk. The driver changed the colon after `"monotonic_ns"` to
`!` in slot 0, checked that this was the sole byte change, and verified
that the slot failed JSON decoding at that delimiter. After the next
page fault, Terminal wrote a retirement witness and `/sys/crashes`
reported one queued event, zero drops and four failed storage attempts.
All 131,072 history bytes matched the damaged fixture both during retries
and after orderly shutdown. Read-only `e2fsck -fn` passed on the resulting
volume. [Damage comparison](damaged-history.json) · [Driver results](guest-results.txt)

`just fmt`, `just lint`, and Python compilation of the two modified host
scripts also passed. Forced daemon death after commit and before acknowledgement
was not exercised. There was no physical hardware run and M38b has no
physical qualification gate.

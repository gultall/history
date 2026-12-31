# M38b implementation qualification

Use the production image to verify the installed version. The opt-in image
adds only the fault-injection application under `/tests/m38b_probe`. Both carry
matching kernel, init, and crashd ELFs. The enrolled-data fixture comes from the existing
Bitblast account qualification and provides the owner and Alice accounts.

```sh
python3 tools/ponderosa.py build --system --system-image build/m38b/production-tip.img
PONDEROSA_M38B_TESTS=1 python3 tools/ponderosa.py build --system --system-image build/m38b/qualification-tip.img
just qualify-m38b build/m38b/production-tip.img build/m36b-verified-windows/boot.img build/m38b/tip-version --accel kvm --version-only
just qualify-m38b build/m38b/qualification-tip.img build/m36b-verified-windows/boot.img build/m38b/tip-guest --accel kvm
```

Recorded image SHA-256 values

| Artifact | SHA-256 |
| --- | --- |
| Production system disk | `bdf5b63a5d1933487d6f636197bd99f873c59a4c7299105b145b3908ddc4d84f` |
| Opt-in qualification disk | `29c7feccff486b7ebbd6d826851ca26e3558d271af91439bcbf48892a3edf260` |
| Kernel ELF extracted from both EFI partitions | `f3a6ebb23f03da839359fecfb42e8264b7ec39ca15194a35742f3b7be736a92b` |
| `/bin/init` from both roots | `a5d2560fce1ad271e001adbcc75bdbdbcf2729c53746fe1ea21693b0c8b684ea` |
| `/usr/libexec/crashd` from both roots | `eab0d56952306efbf8619cb4d9141bfe68b815a4c313344a4127dae4bbb3a8d3` |
| Enrolled-data fixture disk | `18f1923148a7389d3364aed618859e785e284d2326da359e53b4fc81ae964246` |

The production [fetch output](fetch.txt) and [/sys/summary](summary.json)
came from the signed-in guest. The host driver matched the Milestone 38b
splash glyphs against the boot framebuffer. In both disk images, the packaged
`/etc/version.jsonc` matched the authoritative configuration byte for byte.

The first guest produced two records while Terminal continued to accept
commands. The next boot read the same two records byte for byte through
the guest's `cat` as Administrator. [Saved readback](after-reboot.jsonl)
omits slot padding. The [next boot's first record](next-boot.json) shows
a distinct boot ID. A later [ring snapshot](retention.json) retained 64
consecutive sequence numbers after overwriting slots from the first
part of the history. Read-only e2fsck passed on the data volume after
guest shutdown.

An incompatible history binding prevented persistence in a separate
guest. The native burst probe observed all 72 children retire with
fault completions. The [live report](blocked-status.json) showed 64
queued events, eight dropped events, and four failed storage attempts.
The guest executed `fetch`, wrote a witness file, and shut down.
[Driver output](guest-results.txt)

# M34c installed guest scanout

These captures come from `dfde206` running in QEMU 11.1.3 with KVM,
four vCPUs, 1 GiB of RAM and an 800×600 desktop. The guest signed in as
Alice on a disposable copy of an M33-enrolled data volume.

- [File selected](file-selected.png) shows the two accessible copies of
  `release notes.txt`, both full paths and both actions enabled.
- [Directory selected](directory-selected.png) shows the directory details
  and only **Open Terminal Here** enabled.
- [Empty search](empty-search.png) shows completed status with zero matches
  and both result actions disabled.
- [Stopped search](stopped-with-matches.png) shows the matches retained
  after cancelling a 9,216-link traversal fixture. The driver selected the
  first retained result and confirmed the launched shell's working directory.
- [Installed splash](installed-splash.png) shows **Milestone 34c**.
  The installed version file matched the tracked version configuration.

```sh
just --tempdir /tmp qualify-m34c build/m34c-review.img build/fix33-fresh-a/split/other.img build/m34c-qualification-3 --accel kvm
```

The production disk SHA-256 is
`d995adc32d2b5fc053e155ac14b424b3599f3c4b1927515d5d6159215d7a077c`.
The unmodified enrollment fixture SHA-256 is
`b3f323be8db23872fc081b66889d496f01b575746d40a89b3f173afc0d587846`.
The raw guest captures, console logs and disposable disk are under
`build/m34c-qualification-3/`.

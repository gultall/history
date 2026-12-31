# M34c corrective qualification

The production image was built from the payload source in
`542f614b60f68611e1012d54e0ba63650db61bd2`. The installed guest used QEMU
11.1.3 with KVM, four vCPUs, 1 GiB of RAM and an 800×600 desktop. It signed
in as Alice on a disposable copy of the enrolled M33 fixture.

```sh
python3 tools/ponderosa.py build --system --system-image build/fix34c-review.img
just --tempdir /tmp qualify-m34c build/fix34c-review.img build/fix33-fresh-a/split/other.img build/fix34c-guest-2 --accel kvm
```

| Artifact | SHA-256 |
| --- | --- |
| Production system disk before guest fixture assembly | `79a98736d305157460dd3fc09577a1ef33bab413e5bfabe395f03faaadf6c6af` |
| Unmodified enrollment fixture | `b3f323be8db23872fc081b66889d496f01b575746d40a89b3f173afc0d587846` |
| Installed Editor ELF | `f70f63c220f522a22f1a75a66fd0071dd922aeafae96ddc13c5fde56f7ae0183` |
| Installed Find ELF | `72da227e5cdf471ba70ab51a91d00c6ee951dfdbeb078d78a27a7f95ed06ccdd` |
| Long document after guest Edit and Ctrl+S | `3cd47ff2519e2cd0c24fc7b7f366edb773cda55effff5e7f532bef543a0a21f6` |

- [Rejected search](rejected-search.png) shows zero matches and disabled result
  actions after submitting an empty root with a prior match selected.
- [Recovery](after-rejected-search.png) shows a fresh unselected result after
  correcting the root and submitting again.
- [Path inspection](long-path-inspected.png) shows the selected result and
  the tail of its 4,137-byte path after keyboard panning.
- [Editor Open](long-document-painted.png) shows the loaded document. The
  driver inserted text, used Ctrl+S, and read back the exact new bytes at the
  original filesystem location.
- [Long Start in](long-start-in-search.png) shows the result of typing the
  full 4,137-byte path into Find and searching the file directly.
- [Splash](version.png) shows **Milestone 34c**. The installed
  `/etc/version.jsonc` matched the tracked configuration.

The negative runs used the production rebuild of the reviewed source
(`571b564`, disk SHA-256
`8eaec7b53ce2d7d2e1bb7534f360f66658679f8fff56b89f0afac2c3377f6e76`).
The updated admission check timed out waiting for the zero-match error
state. A targeted run of the same long-path scenario found and inspected the
result but timed out waiting for Editor to paint the document. The
[original implementation evidence](../m34c/) and
[reviewer captures](../m34c-independent/) identify the earlier candidate.

Raw captures, serial logs and the disposable disk are under
`build/fix34c-guest-2/`. The baseline logs are
`build/fix34c-baseline-admission.log` and `build/fix34c-baseline-path.log`.

# M36d Font Viewer preview qualification

The tested source is `3d25ca40` on local preview branch `m36d-preview`,
based on accepted M36b `1ddaa7cde33b83bf7a81c8621bef414ba63e10df`.
Formal review follows accepted M36c and requires verification on that
integration history. [Implementation](../../../docs/M36d-IMPLEMENTATION.md)

| Executed check | Result |
| --- | --- |
| `just --tempdir /tmp test-font-viewer` | 12 tests passed, including Unicode range and surrogate handling, counted-field edits, hit geometry, buffer growth, menu input and damage. |
| `just --tempdir /tmp test-window-policy test-terminal-grid` | 43 compositor, 13 desktop shell and 11 Terminal tests passed. |
| `just --tempdir /tmp fmt`, `just --tempdir /tmp lint` and `git diff --check` | Passed. |
| `SOURCE_DATE_EPOCH=1795737600 python3 tools/ponderosa.py build --system --system-image build/ponderosa-m36d-candidate.img` | Passed ELF metadata validation, release build, production packaging and offline ext4 checks. SHA-256 `66e03934370e7e2e5179cb4cfea04d49bc35046613c3cffda1e472a83b508b2c`. |
| `python3 tools/qualify_m36d.py SYSTEM ENROLLED OUTPUT` | Passed on Linux QEMU 11.1.3 with KVM, four vCPUs, 1 GiB RAM, 800×600 desktop and a disposable installed disk with the existing Bitblast account fixture. |
| M12c version | The packaged version bytes match the source. The guest capture directly reads **Build M36d (2026.11.27)**. [Splash](version.png) |

The guest driver launched Font Viewer from Programs, edited the specimen,
and selected both [Liberation Sans](liberation-sans-24px.png) and
[JetBrains Mono](jetbrains-mono-24px.png) at 24 px. It observed a larger
specimen at [32 px](jetbrains-mono-32px.png), jumped to a
[missing Unicode scalar](missing-scalar.png), and clicked the cell for
[mapped U+0042](mapped-B.png). Opening an SFNT file with a malformed table
header showed an [error](malformed-ttf.png) and preserved specimen pixels.
A subsequent path open succeeded in the same window.

The driver opened a separate viewer instance with a literal VFS path passed
from the [guest Terminal](command-line.png). It extracted `/etc/fonts.jsonc`
through offline disk readback and compared its bytes with the original and
the packaged source. All three matched. [Serial log](serial.log.gz) ·
[Guest driver](../../../tools/qualify_m36d.py)

The sandboxed KVM device check failed. The escalated check and the installed
guest command succeeded with KVM. Physical ThinkPad validation was not
performed. M36d defines no separate physical hardware gate. No blocking debt
applies to M36d. QUAL-010 remains tracked and the splash received direct
inspection. No debt closure is proposed.
[QUAL-010](../../debt/QUAL-010.md)

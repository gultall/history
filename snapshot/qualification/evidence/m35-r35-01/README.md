# M35 R35-01 corrective qualification

Corrected source `7adae01baf8ee83227204a2779546905718cacc2`. The installed
production image was built with `SOURCE_DATE_EPOCH=1795737600 python3
tools/ponderosa.py build --system --system-image build/m35-corrected.img`.
Both ext4 filesystem checks passed. The version packaged in the installed
fixtures matched `config/version.jsonc` byte for byte. The recorded invitation
screen visibly reads “Build M35 (2026.11.27)” and “2 processors, 935 MiB usable
memory”. The historical review evidence covers its own source revision.
[Independent review evidence](../m35-review/)

| Artifact | SHA-256 |
| --- | --- |
| Corrected production image `build/m35-corrected.img` | `ddc39ef2538112e1ef4901cd4b7f265156a2d7e52936e542c60aeb370c798a4b` |
| Enrolled fixture `build/fix33-fresh-a/split/other.img` | `b3f323be8db23872fc081b66889d496f01b575746d40a89b3f173afc0d587846` |
| Reviewed image `build/m35-review-source.img`, negative control | `dec9506df69fd74d935f9b301804c5cc63215c2d12bc5103d9da0b7f9d551868` |
| Qualified EFI `/ponderosa` | `817fbe5565875ebe75ee9175c38b59f56853ee20c8ed8fdf3cec4eb1af82c91e` |
| Qualified `/bin/init` | `48e40bf48af9b224c6d1ddea70e4966fab4c6c01de7253c4391528931b29d310` |
| Qualified `/bin/greeter` | `481ac0fafc9a66513f6d21827cfe32de7cbf2f4d8ec71ebfef2474700fc76d62` |
| Qualified `/bin/compositor` | `3a7effc22362911f4ea6c6d9959f4311f9d554d657db0838167d728e693e4f77` |
| Qualified `/etc/version.jsonc` | `adc8fb7e5686a4333f58a071fdeac4561ec481da289bee0b9b0769c23370a82b` |
| M12c delayed-work fixture `build/m35-corrected-abi/delayed.img` | `405f12f8062937c4246bed9dc62d6d5b5a25ecfac55236c943c2917220622e82` |
| M12c failure fixture `build/m35-corrected-abi/failure.img` | `690edec3be3af8a6fd1e43f569d63ec0346467a011b0c1dfbc146c1a8f294fea` |

## Installed guests

Linux 7.3.4-300.fc45.x86_64, rustc 1.99.0, QEMU 11.1.3. The sandbox
hid `/dev/kvm`. Host read/write access and the escalated KVM runs succeeded.
All fixtures used disposable disks and 1 GiB RAM.

```sh
just --tempdir /tmp qualify-m35 build/m35-corrected.img \
  build/fix33-fresh-a/split/other.img build/m35-corrected --accel kvm
```

- The 800×600 virtio scanout and 1920×1080 firmware scanout passed actual
  required-service progress, manual sign-in and visible desktop. They used
  four and two vCPUs respectively. [Virtio graphics](normal.log.gz) ·
  [Firmware graphics](firmware.log.gz)
- The two-vCPU, 1920×1080 firmware boots used the production service set and
  isolated PS/2 and virtio keyboard inputs. Both showed entry artwork with
  the invitation absent. The host sent one Esc tap at the first captured
  invitation, keyed by framebuffer pixels. Both replayed pre-Esc diagnostics,
  showed the live Esc result once, and handed off to manual sign-in and the
  desktop. [PS/2 serial](details-ps2.log.gz) · [Virtio serial](details-virtio.log.gz)
- The virtio keyboard run preserved three full frames.
  [Entry artwork](01-splash.png) · [First invitation](02-first-invitation.png) ·
  [Live details](03-escape.png)
- Removing `/bin/greeter` produced three failed launches followed by full-screen
  diagnostics and the text maintenance shell. [Recovery serial](failure.log.gz)
- An extra firmware boot with a virtio pointer and no keyboard showed real
  service progress with no Esc invitation, then reached visible graphical
  sign-in. [Pointer-only serial](pointer-only.log.gz)
- The corrected virtio regression exited 1 against the independently rebuilt
  reviewed image. It detected the Esc keycap on entry artwork while serial was
  still in early boot. The previous qualifier sent input after the serial
  input-window marker and passed the reviewed code. [Negative validator](negative-validator.log.gz) ·
  [Negative guest](negative-guest.log.gz)

## Focused host and legacy checks

- `cargo test -p ponderosa-core` passed 83 tests, including hint bounds across
  packed 16-, 24- and 32-bit modes and padded scanlines. The existing Fedora
  trackpad capture test was ignored.
- `just --tempdir /tmp fmt`, `just --tempdir /tmp lint`, Python byte
  compilation of both changed helpers, and `git diff --check` passed.
  `just --tempdir /tmp test-greeter-input` passed all four tests.
- The M12c `scenario()` driver passed delayed required work on four vCPUs
  and expected fatal work on one vCPU with 512 MiB and KVM. C and Rust
  startup reporting, restricted descendant authority, version pixels and
  text completion or visible fatal diagnostics passed.
  [Delayed ABI serial](abi-delayed.log.gz) · [Failure ABI serial](abi-failure.log.gz)

## Physical gate

The host identifies as a ThinkPad P16s Gen 4 AMD. A run on the designated
ThinkPad P16 Gen 2 is still required for R35-02.

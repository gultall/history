# M36c installed Image Viewer evidence

The production image built from `474925c2` with
`SOURCE_DATE_EPOCH=1795737600` has SHA-256
`9b3027c44a468b3dad25642cb00050d221bfd913d137a27b7a5180eaeaed7dc6`.
QEMU used host KVM, four vCPUs, 1 GiB RAM and an 800 × 600 desktop.
The driver created a disposable copy of the enrolled Bitblast fixture.
Fixtures were inserted into Alice's home before boot, then the guest opened
the files through its normal graphical or Terminal entry point.

```sh
just qualify-m36c build/ponderosa-m36c-candidate.img /tmp/m36a-smoke-__mo3ygs/fixture.img /usr/share/backgrounds/images/stone_bird.jpg build/m36c-candidate-guest --build-date 2026.11.27
```

The installed viewer opened PNG, progressive photographic JPEG, BMP, animated
GIF and a transparent WebP icon. Samples included the aspect-ratio margins
before and after resizing, actual-size pixels, transparency and source color.
A malformed PNG produced a readable error with the previous icon still in
view. A valid BMP then opened in that window. The JPEG opened from Terminal
and the framebuffer showed **320 × 240 px, Actual size**. The driver compared
three interior pixels to the source image. The full local capture is
`build/m36c-candidate-guest/viewer/progressive-jpeg-from-command-line.ppm`.

Three complete intervals sampled for alternating GIF frames were
approximately 635, 193 and 641 ms for the fixture's 180 and 620 ms delays. The host decoder tests
also checked finite repeats, restore-previous disposal, first-frame WebP
canvas offsets and both lossy and lossless animated WebP alpha. The boot
splash was read directly as **Build M36c (2026.11.27)**. Ext4 readback of
`/etc/version.jsonc` matched the authoritative version file.

[Version](version.png) · [Transparent WebP](transparent-webp.png) ·
[Malformed input](malformed-recovery.png) · [Resized fit](resized-fit.png) ·
[Driver results](viewer-results.txt) · [Guest serial](viewer-serial.log.gz)

# M19a implementation evidence

Source tested is `64d3f3af77587d23830a5a7640e58d5308c7386e`.
QEMU 11.1.3 used the pinned OVMF image, q35, TCG and virtio graphics and
input. The fonts rendered inside the guest. QMP supplied menu and close
input and observed scanout.

- Normal image SHA-256 `b7774ce43792f9fb44e15da502751cfbdd68e9ccd2ad024c2c675ef0c9557511`.
  The one- and four-CPU 128 MiB runs observed three antialiased sizes, distinct
  descenders, the missing-character glyph and title-bar Close. Both observed
  the exact `Milestone 19a` splash glyphs. The packaged version bytes matched
  `config/version.jsonc`. [One CPU](font-cpu1.json) · [Four CPUs](font-cpu4.json) ·
  [Desktop scanout](font-demo.png) · [Splash scanout](splash.png)
- Probe image SHA-256 `cfe8fa00d3750a97ff4b2be1db079893a0819573e3b525b3d24b87c2fa89e5da`.
  The 128 MiB, four-CPU guest rendered **Checks passed** after it verified
  missing and malformed fonts, two initialization budgets, real commitment
  failure for a sparse 256 MiB file, raster allocation failure and recovery,
  font metrics, monospace advances, clipping, missing characters, bounded
  cache eviction and full cache release. [Result](font-errors-cpu4.json) ·
  [Probe scanout](font-probe.png)
- The normal image passed the M18b desktop regressions on one and four CPUs
  and the crowded 320×240 regression on four CPUs at 256 MiB. M18a passed
  ordered input, compositor replacement and text-shell recovery on four CPUs.
  [M18b one CPU](m18b-cpu1.json) · [M18b four CPUs](m18b-cpu4.json) ·
  [Crowded](m18b-crowded-cpu4.json) · [M18a four CPUs](m18a-cpu4.json)

The PNG files preserve the source QMP PPM pixels. They were decoded and
compared byte for byte in RGB after conversion.

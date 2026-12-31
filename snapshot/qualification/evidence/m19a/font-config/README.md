# M19a configured fonts and picker evidence

Source tested is `58aa16a1e9e907822e5099464030b1028b41e97d`.
QEMU 11.1.3 used q35, TCG, the pinned OVMF, and virtio graphics and input.
All font rendering, configuration resolution, and catalog enumeration ran in
Ponderosa. The host supplied mouse and keyboard events and sampled scanout.

- One and four CPUs at 128 MiB verified the normal image with exact splash
  pixels for `Milestone 19a`. The packaged version and both font configs
  matched their sources byte for byte. The dropdown offered both VFS fonts.
  Selecting JetBrains Mono changed the specimen. Selecting Liberation Sans
  by name matched the initial shared default, and returning to **System
  default** also restored its label. [One CPU](normal-1.json) ·
  [Four CPUs](normal-4.json) · [Dropdown](dropdown.png) ·
  [JetBrains Mono](jetbrains-mono.png) · [Liberation Sans](liberation-sans.png)
- A JetBrains Mono chrome override and a missing override each changed the
  title raster relative to the normal image. The missing font's guest log
  recorded the bitmap fallback error `-2`. The default specimen raster
  matched byte for byte across the normal, override, and fallback images.
  [Override](override-4.json) · [Fallback](fallback-4.json)
- The font-error image booted at 128 MiB on four CPUs. Its guest assertions
  covered VFS errors, allocation failures, cache release, metrics and
  clipping. The same window remained present and selectable after six
  idle seconds. Selecting the malformed catalog entry retained the prior
  specimen and displayed the error. [Probe](errors-4.json) ·
  [Error scanout](invalid-font.png)
- A four-CPU run used Enter and Space to open the picker, arrows to select,
  Enter to apply a choice, and Escape to dismiss it. [Keyboard](keyboard-4.json)
- The normal image passed M18b on one and four CPUs and its crowded 320×240
  case on four CPUs at 256 MiB. M18a's four-CPU compositor replacement and
  text shell recovery also passed. [M18b one CPU](m18b-normal-1.json) ·
  [M18b four CPUs](m18b-normal-4.json) · [Crowded](m18b-crowded-4.json) ·
  [Crowded scanout](crowded-launch-failed.png) ·
  [M18a recovery](m18a-recovery-4.json)

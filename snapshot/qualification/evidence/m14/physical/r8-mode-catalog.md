# R8 physical mode inventory and BOOT 5 latency (2026-11-16)

The founder supplied [this photograph](r8-mode-catalog.png) following the R8
handoff, and reported:

> one other thing I noticed is, at BOOT 5, the image sits idle for a while and then just dumps the entire boot log in one shot

The photograph shows Limine response revision 1, one display, current mode
3840x2400x32 and count=11. Clearly readable alternatives include 640x480,
800x600, 1024x768, 1280x720, 1280x960, 1600x1200, 1920x1080, 1920x1440
and 1366x768, all 32bpp. The last entry is not transcribed here because its
height is unclear in the photograph. No entry is 1920x1200x32. The 1920x1080
entry has pitch 7680; the active native entry has pitch 15360. This establishes
physical inventory output and explains why the 1920x1200 request did not select
that mode. It does not establish that every listed alternative can be set.

The photo also shows BOOT_RECLAIM with online=28 and loader-references=0,
i8042 registration and init/default-seat attachment followed by service startup.
It does not independently qualify the complete shell/environment/clock/indicator
checklist; retain the earlier founder's shell and Caps Lock report separately.

Source inspection locates `framebuffer::buffer_console()` between BOOT 5 and
BOOT 6. It allocates/indexes the full shadow and snapshots existing device pixels
with volatile eight-byte reads. At the reported pitch/height that is 36,864,000
bytes and 4,608,000 full qword reads from the WC framebuffer. Device reads are a
likely bottleneck, but no physical timings distinguish allocation, copying and
root-switch costs yet. Runtime scrolling then reads the RAM shadow. The mirrored
console writes each log directly; there is no deferred boot-log replay queue.
The observation is consistent with shadow setup finishing before the remaining
boot messages run quickly. BOOT 5 latency remains an unresolved performance
limitation. No optimization, mode-request change or replacement image was made
as part of recording this evidence.

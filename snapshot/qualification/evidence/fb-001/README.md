# FB-001 diagnostic correction evidence

Base: ca8028afaadaeb4b7a82bbc17bb869d0b6d4072b (accepted M3).
Local branch: fix_fb_001_dev. Captures made with the harness/documentation changes
uncommitted; each manifest records the actual source status and artifact hashes.
No guest source changed. QEMU and OVMF passed the existing platform pin checks.

`results.json` records fresh QEMU and archived-image comparisons. Each fresh case
contains serial, QEMU diagnostics, the original capture manifest, and lossless PNG
copies of the QMP PPMs. `sha256.json` hashes these evidence files. The original PPMs
remain in `build/fb-001/`; PNG copies preserve their decoded RGB pixels.

Rebuild and reproduce, substituting 1/4 CPUs and omitting --capture-splash for
unpaused cases:

```sh
python3 tools/ponderosa.py build
python3 tools/demo_m1.py --capture-splash --cpus 4 --ram 128 --seconds .3 --output build/fb-001/paused-4
python3 tools/check_framebuffer.py build/fb-001/paused-4/framebuffer.ppm build/fb-001/paused-4/serial.log --check-vm
python3 -m unittest discover -s tools -p 'test_*.py'
```

To recheck archived PNG evidence, convert to RGB PPM with an image utility, then
pass the PPM and matching serial log to the checker. The evidence preparation
used Pillow's `Image.open(png).convert('RGB').save(ppm)`; Pillow is not a runtime
dependency of the checker. The archived M2, M3 raw-VRAM, and M3 normal images all
pass the boot check. M3 normal passes --check-vm. M3 raw-VRAM fails that strict
check with 100 differing pixels: its VM row contains `failure=-1C2`, from a
complete C glyph interleaved before the final 2. The eleven preceding boot rows
are intact in all three archived images. Serial ordering need not match SMP
framebuffer ordering.

ThinkPad testing was explicitly waived by the founder. Integration and the
annotated fix_fb_001 tag were approved by the founder after QEMU validation.

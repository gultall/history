# Independent M9c validation

Reviewed implementation tip: 87831f8d0b893f44758b905b3a669881ef6010f9.
Base: 1d172d6bee64e62d633f69db55e7f0cd40efcb93. No executable source edits.
The founder explicitly authorized QEMU-only validation for M9c during review;
no physical qualification is claimed. See root MILESTONE_REVIEW.md for disposition.

Executed sequentially from the repository root:

```sh
just fmt
rustfmt --edition 2024 --check payloads/filesystem.rs payloads/lib/ponderosa.rs
just lint
just test
just qualify-m9c
just build
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output build/m9c-review-normal1
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --capture-splash --width 1600 --height 1200 --cpus 4 --ram 128 --seconds 0 --output build/m9c-review-normal4
python3 tools/check_framebuffer.py build/m9c-review-normal4/framebuffer.ppm build/m9c-review-normal4/serial.log
```

All listed commands passed. fmt/lint/test/build and normal logs retain tool output.
Qualification recipe runs `python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128`
then the same with four CPUs. Per-case logs/JSON and manifests retain commands,
versions, source and artifact identity. One/four CPU elapsed times: 42.17/23.41 s,
exit 33. Four-CPU parallel/VM overlap: 1.991/2.709. Both ELF hashes equal the
implementation's d5e3c670842245661d26a70954fb31a44b5cdea344d78b9d39737aeee2e83856.
The dirty source flag reflects only reviewer evidence. fingerprints-check.txt
records comparison of all 88 entries in ../m9c/source-fingerprints.json.

Normal directories retain serial logs, QEMU diagnostics, manifests and lossless
PNG conversions of PPM screenshots. Four-CPU splash/runtime were visually inspected;
the boot summary also matched 307200 pixels exactly. One-CPU runtime visibly
wrapped over boot rows and is not used for a boot-summary comparison. Original
PPMs remain under ignored build/. PNG conversion changed no pixels.

Independent source/documentation whitespace checks passed; full diff whitespace
warnings refer to firmware CRLF preserved in raw serial logs. Implementation
reported evidence was examined separately, including its failed wrapped-screen
comparison. No failed independent test is represented as a pass.

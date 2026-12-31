# Independent PAYLOAD-001 evidence

See the root MILESTONE_REVIEW.md for scope, commands, results and verdict.
All runs used executable sources at 79250b9f2a8114287066f026b2a5b6be0076d497.
The four-CPU qualification manifest records build hashes/tool versions; individual
case JSON/log files preserve all three independent guests. Firmware CRLF and NUL
bytes in serial logs are intentional. No hardware or publication evidence is claimed.

Additional checks:

- `llvm-objdump -d build/zero_state.o build/example_rust.o build/demand_worker.o build/migrate.o` produced probe-disassembly.txt.
- Linker rejection: for each `.data.test` and `.bss.test`, compile a temporary C
  source containing `__attribute__((section("SECTION"))) int writable;` and
  `void payload_main(void) {}` with `clang -c -target x86_64-none-elf -ffreestanding`,
  then run `ld.lld -T payloads/link.ld --oformat=binary -o /tmp/payload-review-negative.bin build/entry.o /tmp/payload-review-negative.o`.
  Both nonzero exits and intended diagnostics were asserted; see linker-negative.json.
- PNG files are lossless Pillow conversions of QMP PPM captures, after the pixel
  checker ran. Original PPMs were removed to avoid retaining oversized duplicates;
  normal4/manifest.json retains their original capture paths/hashes.
- Standalone Rust formatting and warning-denied wrapper compilation passed.
- Source/documentation diff check excludes raw qualification/evidence logs, whose
  firmware CRLF headers trigger Git trailing-whitespace diagnostics.

SHA256SUMS covers this directory except itself. Review-state pins executable
source and current payload hashes; no implementation source was edited by review.

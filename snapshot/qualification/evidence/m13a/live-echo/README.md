# Immediate shell echo correction

Founder feedback: shell input was visible only after Enter. The shell now flushes
accepted characters immediately and uses destructive Backspace, including wrapped
rows. Enter emits only the newline and executes once; empty-line Backspace leaves
the prompt untouched. The standalone echo fixture remains deferred.

Executed and inspected:

- `cargo test -p ponderosa-core`: 27 passed, including new destructive-Backspace
  framebuffer coverage for lazy wrapping, preceding rows and top-left behavior.
- `python3 tools/qualify_m13a.py --cpus 4 --live-echo-only --no-build` and one-CPU
  equivalent: passed. Actual QEMU virtio keyboard input, framebuffer text before
  Enter, visible deletion, wrapped input erased to identical baseline, empty
  Backspace and single command/output after Enter. Serial/results and compressed
  PPMs retained. One-CPU check was repeated after the final diagnostic-newline
  cleanup and restoring the default image; both passed.
- `python3 tools/qualify_m12d.py --cpus 4 --mode normal`: retained two-keyboard
  echo fixture passed, including its no-echo-before-Enter behavior.
- `just lint`: full configured matrix passed. `just fmt`, standalone binding
  rustfmt, 40 Python tests, and parser ASan/UBSan passed.
- Final `python3 tools/ponderosa.py build`: normal default shell image passed. No
  additional broad guest or physical-hardware qualification was performed.

The source hashes and final built kernel/shell hashes are recorded. Core/kernel
logic is identical between one/four-CPU live tests. Final userspace-only cleanup
removed a redundant flush and puts loss/allocation diagnostics on a fresh line;
no input or parser algorithm changed. One-CPU live input was rechecked afterward.
Tests do not claim injected live-echo loss/OOM or physical-machine coverage.

Call 0's byte-8 text editing semantics are documented alongside both C/Rust
wrapper comments; registers, accepted-input-byte count, errors, clobbers and
buffer ownership remain unchanged. New framebuffer erasure is allocation-free
and bounded to one text cell under the existing output lock. Raw serial logs
preserve BS SPACE BS bytes; gzip screenshots retain the actual visible pixels.

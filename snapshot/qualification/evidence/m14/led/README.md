# M14 approved LED extension evidence

Runtime: `ab49f1d0016a0d8bda8d5165ec06bfedab00324e` on local
`milestone_14_dev`, based on accepted M13c
`ccb4f32186f6736eecbc6809cec45bd18b5bf5c1`. Transport increment: `4236640`.
This is implementation/QEMU evidence, not independent approval or physical lamp
qualification. R7 was prepared from a clean runtime commit; manifest records
exact production image/kernel hashes. Trace test builds enable `input-led-tests`
only to report real completed ACK transactions; no scan/reply injection is added.

Executed commands and results:

- `cargo test -p ponderosa-core`: 40 passed, including five LED mechanism tests.
- `python3 -m unittest discover -s tools -p 'test_*.py'`: 42 passed.
- `just fmt lint`: configured matrix passed, including the LED trace feature.
- `just test-shell test-shell-history test-shell-variables`: sanitizer checks passed.
- `python3 tools/qualify_m12d.py --mode native --cpus 1` and `--cpus 4`:
  C/Rust ABI, authority/grants, allocation-disabled submission, backend partial
  failure, unsupported/disconnected/terminal sources and exact resource
  reclamation passed, alongside existing seat races and rollback checks.
- `just qualify-m14-leds`: real PS/2 ACK completion and init/shell lock policy
  passed on one/four CPUs and four CPUs with mixed PS/2/virtio sources. Includes
  repeat suppression, rapid toggles, initial/respawn reset and command/clock use.
- `just prepare-m14-hardware build/m14-hardware-r7` and
  `just qualify-m14-usb build/m14-hardware-r7`: full production builds and exact
  shell/echo/failure image demonstrations passed on four CPUs without HPET.

The final LED trace run and hardware preparation ran serially after commit;
the initial exploratory QMP run was blocked by sandbox socket permissions and
was rerun successfully with local-socket access. A preliminary LED build and lint
build overlapped; final trace runs rebuilt serially and supersede that image.
The additional per-byte timeout/RESEND and zero-allocation cases were added after
initial passes and rerun successfully. Logs report actual executed results.
PPM captures are losslessly gzip-compressed; result JSON records test mode and
production image SHA where applicable. Physical lamps, physical fault behavior
and outstanding M14 hardware criteria remain unverified. The previously disclosed
intermediate IPC assertion remains recorded separately; this extension does not
claim a causal resolution. No technical debt is closed.

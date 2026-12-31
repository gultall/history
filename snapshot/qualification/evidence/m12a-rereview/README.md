# Independent M12a corrective re-review evidence

Reviewed clean submission: `cea8102aa5162a4f88c52f49e57b153fffa5c411`.
Accepted base: `986e15eb01eb1b24618f4cbb11db22c1113ae1aa`.
See the root MILESTONE_REVIEW.md for the changes-required disposition and R12A-03.
These files are validation evidence, not acceptance or publication.

- `process/`: independent native public-call guests, one/four CPUs, exit 33.
- `init/`: all 37 actual guest configuration/supervision cases at each CPU count.
  Each retains configuration, serial/stderr, result provenance and framebuffer.
  Expected-fatal boots were host-stopped after observing the expected diagnostic.
- `negative/`: isolated-clone second-read mutation, exact patch and defective-source
  hash, runner log and result. PASS means the defective guest was rejected at the
  controlled boundary-7 timeout. This checkout's implementation was not modified.
- `preservation/`: only the independently executed 128 MiB one/four-CPU cases,
  with manifests saved after each run. Historical unrelated build-directory
  results/images are deliberately excluded.
- `keyboard/`: focused input/regression and normal default-init demonstrations
  on both CPU counts. Real QMP key transitions feed guest device/translation code.
  Normal boots are host-stopped, not exit-33 runs.
- `host/`: complete host/driver logs, environment and 137 source fingerprints,
  sequential regression command/result records, archival script and source-level
  call-chain finding. `finding.txt.gz` is static review reasoning, not a claim of
  an executed deadlock reproduction. Original initial command invocations and
  results are also specified in MILESTONE_REVIEW.md.
- `framebuffer-conversions.json`: hashes of original PPM bytes and decoded RGB.
  Every retained PNG was checked pixel-for-pixel against its original capture.
- `SHA256SUMS`: archive hashes, excluding itself.

All positive guest records identify the clean reviewed commit. Submitted evidence
was independently checked: 137 source fingerprints and 519 checksum entries
matched, but positive results here come from new executions. No production source
was instrumented. The negative test used an independent temporary clone.

`.log.gz`, `.stderr.gz` and `.txt.gz` preserve original bytes (including firmware
control characters). Read them with `gzip -cd`. Per-run paths/hashes are retained
without relabeling images or commits. Source changes after execution are solely
review documentation/evidence. The reviewer viewed alternative parse-order and
normal four-CPU editing captures. The restored normal image excludes service_probe.

Reproduce using the exact commands in MILESTONE_REVIEW.md and
`host/remaining-commands.jsonl`. Use the repository toolchain and OVMF, and permit
local Unix QMP sockets. Run image-producing checks sequentially. Additional
standalone checks were:

```sh
rustfmt --edition 2024 --check payloads/lib/ponderosa.rs payloads/example.rs payloads/process.rs
clippy-driver --edition 2024 --target x86_64-unknown-none --crate-name ponderosa_syscall \
  --crate-type rlib payloads/lib/ponderosa.rs -o /tmp/m12a-review-current/wrapper.rlib \
  -D warnings -D clippy::undocumented_unsafe_blocks
```

Physical hardware and advancing OS-version checks are not due until the milestones
specified in the approved schedule. No such success is inferred from QEMU.

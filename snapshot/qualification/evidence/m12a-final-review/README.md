# Independent M12a final review evidence

Reviewed clean submission: `5957bab056676b4c9cbfdbe03885634040df4492`.
Accepted M11c base: `986e15eb01eb1b24618f4cbb11db22c1113ae1aa`.
See root MILESTONE_REVIEW.md for acceptance, finding resolutions and debt closure.
This archive records validation, not a claim that remote publication has occurred.

- `process/`: newly executed one/four-CPU native process/grant/wait/rollback runs.
- `init/`: 17 selected configuration/supervision cases on each CPU count; actual
  guest configurations, commands, serial/stderr, results and framebuffers.
- `normal/`: newly executed default-init keyboard demonstrations on one/four CPUs.
- `host/`: host test/lint logs, environment, 138 source fingerprints and comparison
  with prior independent review, exact initial and subsequent command records,
  runner/archive scripts, normal-image hashes and reviewer-viewed framebuffers.
- `host/negative-*/`: isolated local clones' patches, source hashes, original
  expected-failing guest results and successful negative-driver results. Three
  lock-order mutations exit 35 with the required assertion; the two-read mutation
  reaches boundary 7 and times out at 35 seconds. None changes the reviewed source.
- `host/preservation{1,4}/`: current manifests and guest logs/results for only the
  independently rerun 128 MiB cases. Historical other build-directory cases are
  not included. Both exit 33; SMP host overlap 1.995, VM overlap 2.393.
- `previous-review.md`: unchanged previous independent report, including the
  former blocking finding and full coverage mapping. Its original archive remains
  under `../m12a-rereview/`; unaffected qualification is retained with source
  correspondence rather than represented as newly run.

All positive runs identify clean 5957bab. Main-checkout image-producing guest
commands ran sequentially. Host lint/payload compilation overlapped the already
built process guests without changing their images. Negative clones used their
own build paths. Source changes after execution are only review/debt/evidence.

The initial sandboxed init attempt could not establish QMP and is retained as
`host/init1.log.gz`; the retry with local socket access passed all 17 cases.
Expected-fatal init guests and normal guests are host-stopped after observation,
not exit-33 runs. The complete normal image was restored and excludes service_probe.
Physical hardware and milestone version-display qualification are not due at M12a.

Reproduce common checks with `just test`, `just fmt`, `just lint`,
`just qualify-m12a`, and `just build`. Exact additional commands and selected
init cases are in `host/initial-commands.json`, `host/commands.jsonl` and
`host/remaining.py`. QMP runners require local Unix socket access.

Log/text/stderr bytes are gzip-compressed unchanged. All captured PPMs were
converted to PNG and checked pixel-for-pixel; framebuffer-conversions.json records
original file/RGB hashes. SHA256SUMS covers every archive file except itself.
The reviewer visually inspected alternative configuration and normal editing.

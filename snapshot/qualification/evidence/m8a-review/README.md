# Independent M8a review evidence

Disposition: changes required; see ../../../MILESTONE_REVIEW.md. No publication.
Reviewed source: 9d00a10e733209ccfeaf70e6d2cf02990173fdbb, based on
fdceea44afd87324365a25c04cf788c2de44284a. Founder approved QEMU-only M8a validation.

Original-source checks and logs:

- `just fmt lint test`: checks.log.
- `python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128`: q1.log,
  cpu1-ram128.log/json and qualification1-manifest.json.
- Same with `--cpus 4`: q4.log, cpu4-ram128.log/json and qualification4-manifest.json.
- `just build`: build.log and restored-build.log.
- Normal demos: normal1/normal4 logs, serial logs, manifests and PNGs. Full commands
  are in the review report. normal1 is the final sequential run after restoring
  the temporary probe; an earlier successful normal1 overlapped a subsequent build
  and is deliberately not used as final evidence.
- Pixel comparison: framebuffer-check.json. PNGs are lossless conversions of QMP
  PPM captures; normal4 framebuffer and splash were visually inspected.
- Separate Rust formatting and warning-denied library build passed; commands in
  the review report produced no diagnostic output.
- review-state.json independently compares every submitted source hash after
  removing the probe. All match. No production correction was retained.

## R8A-01 reproduction

`descriptor-probe.patch` adds only a qualification test to kernel/src/ipc_tests.rs.
Against the reviewed source, apply that patch and run:

```
python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128
```

The test invokes the production syscall handler with a 48-byte descriptor whose
last zero byte lies on an untouched demand page. It asserts successful 32-byte
delivery and observes exactly one frame allocation. The guest log records:

```
REVIEW_R8A_01 receive-descriptor allocated=1 delivered=32
```

descriptor-probe-build.log, descriptor-probe-guest.log,
descriptor-probe-result.json and descriptor-probe-manifest.json preserve this run.
The run exits 33 because the reproduction asserts the existing defective behavior;
it is not proof of conformity to the allocation-free contract. Production sources
were unchanged during it. The patch was removed afterward and the complete normal
image rebuilt from the submitted sources. Do not leave the probe installed as a
passing acceptance test: the implementation agent should add a regression test
for the corrected non-populating descriptor behavior and wrapper contract.

No ThinkPad run, remote push, integration or milestone tag was performed.

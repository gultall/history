# M12b policy verification

Implementation verification date: 2026-11-13. This is evidence for independent
review, not milestone acceptance. Accepted M12a base:
`1c1bfb45f14513ebf5e43f4863b540c0530c90b7`; local branch `milestone_12b_dev`.
Fetched `origin/master`, local master and the peeled published `milestone_12a`
tag agreed on that commit; `git ls-remote` confirmed the remote branch and tag.

## Scope and source checks

[System policy](../../../docs/TIME-POLICY.md), [configuration conventions](../../../config/README.md),
the repository README and architecture record make the policy discoverable.
The RTC-as-UTC convention comes directly from M12b's approved requirement. This
does not verify the current setting of a physical RTC. No clock facilities,
runtime timezone file or service configuration fields are added.

Primary sources retrieved and inspected on the verification date:

- [IANA North America data](https://data.iana.org/time-zones/tzdb/northamerica):
  `America/Denver`'s current era has standard offset −07:00, US rules and
  `M%sT` abbreviations. The US rules since 2007 add one hour on March's second
  Sunday at 02:00 local and remove it on November's first Sunday at 02:00 local.
  The [retrieved tzdb version](https://data.iana.org/time-zones/tzdb/version)
  was `2026f`.
- [NIST Daylight Saving Time Rules](https://www.nist.gov/pml/time-and-frequency-division/popular-links/daylight-saving-time-dst):
  independently confirms those local transition rules and specifically identifies
  March 8 and November 1 for 2026.
- M13, M15, M44 and M62 in MILESTONES.md were compared with the policy's consumer
  table: UTC initialization, DST-aware `now`, physical qualification, shared
  timezone database/configuration, installer reuse and ambiguous input handling
  agree. M12b does not amend those acceptance criteria.

## Host vector check

[Recorded output](policy-verification.txt) contains six passing comparisons with
the installed IANA timezone data, its version and timezone-file SHA256. It covers
winter/summer offsets and the exact seconds on both sides of the 2026 DST
transitions, including the repeated hour. Reproduce the comparisons from the
repository root with Python 3 and installed system tzdata:

```sh
python3 - <<'PY'
from datetime import datetime
from pathlib import Path
import re
from zoneinfo import ZoneInfo

rows = re.findall(r'^\| (2026-\d\d-\d\d \d\d:\d\d:\d\d)Z \| (.*?) \|$',
                  Path('docs/TIME-POLICY.md').read_text(), re.M)
assert len(rows) == 6
for utc, expected in rows:
    local = datetime.fromisoformat(utc + '+00:00').astimezone(ZoneInfo('America/Denver'))
    offset = local.strftime('%z')
    actual = (local.strftime('%Y-%m-%d %H:%M:%S ') + offset[:3] + ':' + offset[3:]
              + local.strftime(' %Z'))
    assert actual == expected.replace('−', '-'), (utc, actual, expected)
    print(utc + 'Z -> ' + actual + f' fold={local.fold}: PASS')
PY
```

This is a host policy check only. No guest wall-clock execution, UTC RTC read,
physical ThinkPad run, M44 configuration persistence or M62 installer execution
is claimed. Their demonstrations belong to those later milestones. Independent
review still needs to verify the policy and its downstream traceability.

Build, lint and preservation demonstration results are recorded in the
[implementation handoff](../../../MILESTONE_HANDOFF.md).

## Preservation artifacts

- [Full configured lint output](lint.log) and [normal image build](build.log).
- [Guest result](guest-result.json) with actual QEMU command, image/firmware hashes
  and source hashes; [serial log](guest-serial.log); [framebuffer](guest-framebuffer.png)
  converted losslessly from the runner's editing.ppm and
  [decoded text](guest-framebuffer.txt). Result: passed, four CPUs, 8.385 seconds;
  observed then host-stopped. The framebuffer was visually inspected.
- [Initial sandbox attempt](sandbox-guest-attempt.log) and
  [QEMU error](sandbox-qemu-stderr.log): local QMP socket binding was denied;
  this attempt did not exercise guest behavior. The retry had local socket access.

The guest result's `dirty: true` records untracked verification logs produced
after the policy commit. No executable source was modified; the complete
milestone diff contains documentation/evidence only. Normal startup diagnostics
can interleave as already documented at M12a; hello and edited AC remain visible.
The normal image is retained in build/ponderosa.img. No broad guest qualification
or physical hardware test was run for this policy-only change.

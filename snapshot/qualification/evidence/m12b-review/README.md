# Independent M12b review evidence

Reviewed 2026-11-14 at c9e706a718d81def71a693ceeda4b0f64be14bca.
Only reviewer evidence was untracked during execution; runtime sources equal
accepted M12a. Commands run from the repository root:

- Policy vector Python recipe from ../m12b/README.md, independently executed
  with assertions for all six rows; local Markdown link existence checked for
  TIME-POLICY.md, config/README.md and the implementation evidence README.
  Output: policy-check.txt (Python 3.15.2, tzdata 2026f).
- `just test`: test.log, 22 Rust and 36 Python tests pass.
- `just build`: build.log, normal system image built successfully.
- `just fmt`: fmt.log, pass.
- `python3 tools/qualify_m11c.py --normal --cpus 4 --no-build`:
  guest-run.log and archived guest artifacts record the independent run.
- `git diff --check milestone_12a HEAD -- '*.md'`: pass.
- `git fetch origin --tags` and remote ref inspection: accepted master and
  peeled milestone_12a both 1c1bfb45f14513ebf5e43f4863b540c0530c90b7;
  milestone_12b absent. Initial sandbox fetch could not write FETCH_HEAD;
  authorized execution succeeded.

Primary sources independently retrieved with the web tool on the review date:
[IANA North America](https://data.iana.org/time-zones/tzdb/northamerica)
(lines 179–180, 466–471) confirms the Denver identity, standard offset and US
rules; [NIST](https://www.nist.gov/pml/time-and-frequency-division/popular-links/daylight-saving-time-dst)
confirms the local transition behavior and 2026 dates. The six examples agree.
UTC RTC storage is verified against the approved M12b contract, not inferred
from either source or from the physical machine. M13, M15, M44 and M62 were
compared directly with the policy consumer table.

The complete implementation diff contains only Markdown and evidence. No syscall,
wrapper, kernel, userspace, build input or consumed configuration changed.
Submitted build/lint/guest evidence was inspected; source hashes remain applicable.
The reported implementation test/fmt results without retained logs are claims,
not independent evidence; the new executions above establish their results.
Raw capture CRLF and trailing framebuffer rows are retained intentionally.

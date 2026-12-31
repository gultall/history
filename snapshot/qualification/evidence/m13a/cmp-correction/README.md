# R13A-01 / R13A-02 correction evidence

Local implementation correction only; independent review remains required.

`just --tempdir /tmp test-cmp` compiled the real `payloads/commands/cmp.c` and
`tools/cmp_unit.c` with Clang 23.1.5, `-Wall -Wextra -Werror` and ASan/UBSan.
All 12 cases passed; see `unit.log`. Explicit handle-close counts verify cleanup.
LeakSanitizer is disabled (`detect_leaks=0`); cmp allocates no dynamic storage.

The host adapter supplies legal asymmetric positive read prefixes, zero-byte EOF,
negative read errors, and console zero/error results. It never enters a guest
image. Cases cover either/both short readers, 9000-byte identical data, either
shorter file, a first differing byte at offset 4096 across refills, errors after
prefixes, output failure, partial-open cleanup and empty files. Result statuses,
diagnostic byte positions and exact close counts are asserted.

Initial test compilation corrected the descriptor field name and explicit
parentheses; an initial case exposed unsigned promotion of the adapter's negative
open result, corrected with an explicit signed cast. Those attempts were not
passes. Plain `just test-cmp` could not create its recipe directory under the
sandbox's read-only `/ARCHIVE/runtime`; the successful command uses `/tmp` explicitly.

No system-image build or guest run was performed by this correction agent while
the independent reviewer was using the existing image. The reviewer must execute
the affected guest validation on the corrected implementation. No syscall ABI,
reference or wrapper changes are required: the existing read-prefix and console
failure contracts already describe the behavior now handled by the utility.

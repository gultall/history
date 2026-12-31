# ThinkPad P16 Gen 2 ACPI evidence for M44

The founder supplied the capture on 2026-12-16 and authorized retaining it
in the repository. This directory tracks the tables needed to reproduce
the M44 findings. The Windows licensing table and unrelated tables are
outside this evidence set.

| File | Relevance |
| --- | --- |
| `dsdt.dat` | `BAT0._BIX`, `BAT0._BIF`, `GBIX`, EC field declarations, and `_Q14` and `_Q15` |
| `ecdt.dat` | Lenovo `TP-N3T` EC identity, ports and GPE |
| `facp.dat` | SCI and ACPI mode handoff |
| `ssdt6.dat` | Discrete GPU video bus and `DEDP` |
| `ssdt11.dat` | Integrated GPU video bus and competing `_DOS` method |
| `ssdt16.dat` | Lenovo `ADebTabl` firmware debug ring |

Use ACPICA `iasl -d` on copies of the individual AML files. For an
interpreter replay, loading the DSDT with the three listed SSDTs and
simulated operation regions resolves the battery methods. The replay
exercises AML control flow and package conversion. Real capacity values
require the embedded controller on the ThinkPad.

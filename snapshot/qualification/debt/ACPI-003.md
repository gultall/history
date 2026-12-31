# ACPI-003 · Verify ThinkPad Cool Quiet on Lap transitions

**Open, pending investigation. No milestone assigned.** The founder
approved deferring the physical Intel lap-mode demonstration and matched
Fedora comparison at [M45h](../../milestones/45/45h.md) acceptance.

On the ThinkPad P16 Gen 2 (21FACTO1WW), Gultall received the separate
`_Q75` DPR event during movement. The fixup8 trial recorded no `_Q3C`
reply or transition in the thermal state. All 37 Fedora `dytc_lapmode`
samples were zero over 36 seconds. Placement times and power conditions
were not recorded. These observations leave the trigger and cause
undetermined. They do not establish a Linux defect.

The [captured firmware](../evidence/thinkpad-hardware/p16_acpi/dsdt.dat)
reads `CQLS` in `_Q3C` and calls `DYTC` to update `VCQL`. Guest tests
exercise dispatch and state observation in both directions. Physical
thermal policy changes on the designated laptop remain unverified.
The founder accepted the remaining runtime AML qualification separately.
See the [review](../../MILESTONE_REVIEW.md) for the hardware trials.

## Closure criteria

Before claiming or relying on physical lap-mode support, establish the
firmware prerequisites and reproduce the trigger on the designated
machine. Record power source, firmware settings, thermal profile and
placement times for matching Gultall and Fedora trials. Trace EC
delivery, method completion and observable thermal state through entry
and exit. Correct any Gultall defect and retain the comparison and
regression evidence. If the platform cannot provide the feature, record
the evidence and obtain founder disposition.

# QUAL-008 — Legacy ramfs qualification stops during inventory seeding

Resolved in M34d corrective review. The original gate follows.

Before using a stock legacy ramfs workload as acceptance evidence,
make the seeder create the parent directories required by its packaged
file inventory and verify a stock image reaches the intended assertions.

The accepted M31j base and M32a both package files below
`/usr/share/licenses`. The legacy seeder creates `/usr/fonts` and then
resolves each inventory parent. Missing directories stop initial workload
startup. The M32a legacy block serial log ends at
`initial workloads unavailable: Invalid` before the block assertions run.
The review's isolated fixture supplies the missing directories. The M32a
production GPT image has a complete tree and boots independently. This
allows deferral for the production login milestone.

[Legacy seeder](../../kernel/src/executable.rs#L278) · [Inventory](../../tools/gultall.py#L431)

M34d corrective submission added the missing asset parents to the ramfs
seeder. A stock focused seat image booted with four KVM vCPUs and 512 MiB and
reached its routing assertions. The broader historical seat probe has a
separate manager-grant and raw-input fixture mismatch. Independent
disposition of the seeder correction remains pending.
[Corrective qualification](../evidence/m34d-corrected/README.md)

Independent review rebuilt the stock focused seat fixture on source through
`061eede`. With four KVM vCPUs and 512 MiB it completed inventory seeding,
reached the exclusive routing assertions and exited with the expected
status. This resolves the missing-parent defect. The historical seat
harness migration remains tracked separately under [QUAL-001](QUAL-001.md).

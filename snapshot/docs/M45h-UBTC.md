# AMD USB-C notification and private EC mailbox

The AMD P16s Gen 4 AC disconnect log contains a successful `_Q27`
notification followed by a denied 8-bit `_Q4F` SystemMemory read.
`_Q26` subsequently delivered the reconnect notification. The original
log lacks the physical address. The trace below identifies the first
access on the captured USB-C path and explains the current refusal.

## Firmware resources

The [DSDT](../qualification/evidence/m45e/amd-p16s/firmware/DSDT.dat)
calls `UBTC.NTFY` from `_Q4F` when present.
[SSDT3](../qualification/evidence/m45e/amd-p16s/firmware/SSDT3.dat)
defines that callback under the `USBC000` device. The device depends
on the EC and advertises one writable 4 KiB page at `0x74ee5000` in
`_CRS`. Its `USBC` operation region uses the first 48 bytes.

`NTFY` calls `ECRD`, which calls `SECM(2)` to refresh status. This
touches a second 48-byte region, `SUSC`, beginning at `0xfeec2100`.
The first read is its command byte `SCMD`. The EC's separate `ECMM`
operation region at `0xfeec2000` ends exactly where `SUSC` starts.
The [ECDT](../qualification/evidence/m45e/amd-p16s/firmware/ECDT.dat)
describes the EC ports and GPE. None of these resources establishes
ownership of the additional mailbox. The DSDT PCI root producer window
covering this address describes bus space. The
[PCI inventory](../qualification/evidence/m45e/amd-p16s/pci.txt)
identifies an FCH LPC bridge at 00:14.3, but supplies no active eSPI
memory decode window associating these bytes with the EC.

The firmware's `UBSY` mutex and field Global Lock rules serialize access.
They cannot establish device completion. `SECM` polls a busy command
up to 100 times, then writes the new command even if still busy. Its
second bounded wait can also expire with the command outstanding.
`ECRD` then waits 25 ms, copies 16 input and four status bytes to
`USBC`, and returns to the notification path. Allowing the entire
page could overwrite an active transaction or deliver stale status.

Keep this operation refused until a hardware owner can validate the
decoded range, exclude conflicts, and enforce idle-before-command and
completion-before-consumption across timeouts. Preserve the separate
AC, battery, and power-button paths.

## Guest isolation regression

Run with iASL on PATH and an unused output directory.

```sh
python3 tools/qualify_m45h_ubtc.py --image build/m45h-fixup4/gultall-m45h-fixup4.img \
    --output build/ubtc-review --accel kvm
```

The [harness](../tools/qualify_m45h_ubtc.py) relocates only `SUSC`
in the captured SSDT to an observable QEMU shared BAR and updates the
checksum. A [one-shot AC sampler](../tools/fixtures/m45h-ubtc.asl)
invokes the actual `NTFY` callback without a physical EC. This exercises
the nested AML access and recovery. It does not generate a real `_Q4F`
query or demonstrate successful USB-C status transfer.

On fixup4 under KVM the guest rejected the byte read at page offset
`0x100` in `SECM`, kept the observed 4 KiB unchanged, delivered two
subsequent power-button events without polling fallback, reported AC
connected on a later sample, and completed S5.

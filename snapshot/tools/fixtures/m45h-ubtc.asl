// Drive the captured AMD USB-C status callback once from the AC sampler.
// QEMU supplies no physical embedded controller or _Q4F query.
DefinitionBlock ("", "SSDT", 2, "FOREST", "USBCHECK", 1)
{
    External (\_SB.UBTC.NTFY, MethodObj)
    External (\_SB.PCI0, DeviceObj)
    // Resolve the captured _DEP package without binding a nonexistent EC.
    Scope (\_SB.PCI0)
    {
        Device (LPC0)
        {
            Name (_ADR, 0x001F0000)
            Device (EC0)
            {
                Name (_HID, "PNP0C09")
                Name (_STA, Zero)
            }
        }
    }
    Name (DONE, Zero)
    Device (ACX0)
    {
        Name (_HID, "ACPI0003")
        Method (_PSR, 0, Serialized)
        {
            If (!DONE)
            {
                DONE = One
                \_SB.UBTC.NTFY ()
                Store ("UBTC callback unexpectedly returned", Debug)
            }
            Return (One)
        }
    }
}

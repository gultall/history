// The EC is the sole button source on a control-method system.
DefinitionBlock ("", "SSDT", 2, "SPRUCE", "ECBTTN01", 1)
{
    Scope (\_SB)
    {
        Device (PWRX)
        {
            Name (_HID, "PNP0C0C")
        }
        Device (ECBX)
        {
            Name (_HID, "PNP0C09")
            Name (_GPE, 0x14)
            Name (_CRS, ResourceTemplate ()
            {
                IO (Decode16, 0x827, 0x827, 1, 1)
                IO (Decode16, 0x837, 0x837, 1, 1)
            })
            Method (_Q28, 0, Serialized)
            {
                Notify (PWRX, 0x80)
            }
        }
    }
}

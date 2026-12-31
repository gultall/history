// Mirror the Intel lap-state field geometry in a fixture-owned NVS dword.
DefinitionBlock ("", "SSDT", 2, "SPRUCE", "ECINTEL1", 1)
{
    OperationRegion (MNVS, SystemMemory, 0x55AA1122, 4)
    Field (MNVS, DWordAcc, NoLock, Preserve)
    {
        , 17, VCQL, 1
    }

    Scope (\_SB)
    {
        Device (ECSX)
        {
            Name (_HID, "PNP0C09")
            Name (_GPE, 0x14)
            Name (_CRS, ResourceTemplate ()
            {
                IO (Decode16, 0x827, 0x827, 1, 1)
                IO (Decode16, 0x837, 0x837, 1, 1)
            })
            Method (_Q3C, 0, Serialized)
            {
                VCQL = VCQL ^ One
            }
        }
    }
}

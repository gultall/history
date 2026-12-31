// Mirror the ADL-S community order and PINP and SGOV AnyAcc Preserve store.
DefinitionBlock ("", "SSDT", 2, "FOREST", "ADLSTEST", 1)
{
    Device (PADS)
    {
#ifdef ALT_HID
        Name (_HID, "INTC1056")
#else
        Name (_HID, "INTC1085")
#endif
        Name (_CRS, ResourceTemplate ()
        {
            Memory32Fixed (ReadWrite, 0xD0050000, 0x10000)
            Memory32Fixed (ReadWrite, 0xD0040000, 0x10000)
#ifndef INCOMPLETE
            Memory32Fixed (ReadWrite, 0xD0020000, 0x10000)
#endif
            Memory32Fixed (ReadWrite, 0xD0010000, 0x10000)
#ifdef READ_ONLY
            Memory32Fixed (ReadOnly, 0xD0000000, 0x10000)
#else
            Memory32Fixed (ReadWrite, 0xD0000000, 0x10000)
#endif
        })
    }
#ifdef PINP_CASE
    // DPR1 is group 17, pad 19, active-low TXDIS. Use dynamically
    // created AnyAcc fields as in the P16 GPC0/SPC0 implementation.
    Name (DPR1, Package () { 0x08110013, Zero })
    Method (GPC0, 1, Serialized)
    {
        Local2 = 0xD0000700 + ((Arg0 & 0xFFFF) * 0x10)
        OperationRegion (PDW0, SystemMemory, Local2, 4)
        Field (PDW0, AnyAcc, NoLock, Preserve) { TEMP, 32 }
        Return (TEMP)
    }
    Method (SPC0, 2, Serialized)
    {
        Local2 = 0xD0000700 + ((Arg0 & 0xFFFF) * 0x10)
        OperationRegion (PDW0, SystemMemory, Local2, 4)
#ifdef PINP_SPLIT
        Field (PDW0, ByteAcc, NoLock, Preserve) { TEMP, 32 }
#else
        Field (PDW0, AnyAcc, NoLock, Preserve) { TEMP, 32 }
#endif
#ifdef PINP_COMBINED
        Arg1 &= 0xFFFFFFFE
#endif
#ifdef PINP_SPLIT
        Arg1 ^= One
#endif
#ifdef PINP_UPPER
        Arg1 ^= 0x80000000
#endif
        TEMP = Arg1
    }
    PowerResource (PINP, 0, 0)
    {
        Method (ON, 1, Serialized)
        {
            Local0 = DerefOf (Arg0 [Zero])
            If (DerefOf (Arg0 [One]) == Zero)
            {
                SPC0 (Local0, GPC0 (Local0) & 0xFFFFFEFF)
            }
            Else { SPC0 (Local0, GPC0 (Local0) | 0x0100) }
        }
        Method (OFF, 1, Serialized)
        {
            Local0 = DerefOf (Arg0 [Zero])
            If (DerefOf (Arg0 [One]) == Zero)
            {
                SPC0 (Local0, GPC0 (Local0) | 0x0100)
            }
            Else { SPC0 (Local0, GPC0 (Local0) & 0xFFFFFEFF) }
        }
        Method (_STA) { Return (Zero) }
        Method (_ON) {}
        Method (_OFF) {}
    }
#endif
    Device (ACX0)
    {
        Name (_HID, "ACPI0003")
#ifdef PINP_CASE
        Method (_PSR, 0, Serialized)
        {
#ifdef PINP_OFF
            \PINP.OFF (DPR1)
            Return ((GPC0 (DerefOf (DPR1 [Zero])) & 0x0100) >> 8)
#else
            \PINP.ON (DPR1)
            Return (((GPC0 (DerefOf (DPR1 [Zero])) & 0x0100) >> 8) ^ One)
#endif
        }
#else
#ifdef LOOPBACK
        OperationRegion (PDW0, SystemMemory, 0xD0000880, 4)
#else
        OperationRegion (PDW0, SystemMemory, 0xD0000830, 4)
#endif
#ifdef BAD_BITS
        Field (PDW0, AnyAcc, NoLock, Preserve) { , 1, TEMP, 1 }
#else
        Field (PDW0, AnyAcc, NoLock, Preserve) { TEMP, 1 }
#endif
        Method (_PSR, 0, Serialized)
        {
#ifdef ALT_HID
            TEMP = Zero
            Return (TEMP ^ One)
#else
            TEMP = One
            Return (TEMP)
#endif
        }
#endif
    }
}

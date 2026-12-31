#ifdef GULTALL_BOARD_TWO
DefinitionBlock ("", "SSDT", 2, "PINERY", "FIRTEST9", 1)
{
    OperationRegion (PMTM, SystemIO, 0xB008, 4)
#else
#ifdef GULTALL_ADEBTABL
DefinitionBlock ("", "SSDT", 2, "FOREST", "ADebTabl", 1)
{
    Name (DPTR, 0x00100000)
    Name (EPTR, 0x00110000)
    Method (MDBG, 1, Serialized) { Return (Arg0) }
    OperationRegion (PMTM, SystemIO, 0x0608, 4)
#else
DefinitionBlock ("", "SSDT", 2, "NIMBUS", "ODDFW123", 1)
{
    OperationRegion (PMTM, SystemIO, 0x0608, 4)
#endif
#endif
#ifdef GULTALL_OVERLAP
    Field (PMTM, DWordAcc, NoLock, Preserve) { TICK, 32 }
#else
    Field (PMTM, DWordAcc, Lock, Preserve) { TICK, 32 }
#endif

#ifdef GULTALL_DENIED
    Name (FACB, 0x55AA3344)
    Name (STEP, 0)
    OperationRegion (RAMR, SystemMemory, 0x00100000, 4)
    Field (RAMR, DWordAcc, NoLock, Preserve) { RAMD, 32 }
    OperationRegion (APMB, SystemIO, 0x00B0, 1)
    Field (APMB, ByteAcc, NoLock, Preserve) { SMIB, 8 }
    OperationRegion (APMC, SystemIO, 0x00B2, 1)
    Field (APMC, ByteAcc, NoLock, Preserve) { SCMD, 8 }
    OperationRegion (NOIO, SystemIO, 0x0061, 1)
    Field (NOIO, ByteAcc, NoLock, Preserve) { PITG, 8 }
    OperationRegion (VBDG, SystemIO, 0x3000, 4)
    Field (VBDG, DWordAcc, NoLock, Preserve) { VB00, 32 }

    External (\_SB.PCI0, DeviceObj)

    Scope (\_SB.PCI0)
    {
        OperationRegion (HCFG, PCI_Config, 0, 0x550)
        Field (HCFG, DWordAcc, NoLock, Preserve)
        {
            Offset (0x78),
            CRST, 32,
            Offset (0x548),
            MRMB, 32
        }
        Device (LPC0)
        {
            Name (_ADR, 0x001F0000)
            Device (EC0)
            {
                Name (_HID, "PNP0C09")
                OperationRegion (ECOR, EmbeddedControl, 0, 1)
                Field (ECOR, ByteAcc, NoLock, Preserve) { ECD0, 8 }
                Method (_REG, 2, NotSerialized)
                {
                    If ((Arg0 == 3) && (Arg1 == 1))
                    {
                        PITG = 3
                    }
                }
            }
        }
    }

    Scope (\_SB)
    {
        Device (SEG1)
        {
            Name (_HID, EisaId ("PNP0A08"))
            Name (_SEG, 1)
            Name (_BBN, 0)
            Name (_ADR, 0)
            OperationRegion (PCFG, PCI_Config, 0x10, 4)
            Field (PCFG, DWordAcc, NoLock, Preserve) { PBAR, 32 }
        }
    }

    Device (ACX0)
    {
        Name (_HID, "ACPI0003")
        Method (_PSR, 0, Serialized)
        {
            Increment (STEP)
            If (STEP == 1)
            {
                Store (RAMD, Local0)
            }
            ElseIf (STEP == 2)
            {
                OperationRegion (FACR, SystemMemory, FACB, 4)
                Field (FACR, DWordAcc, NoLock, Preserve) { FACD, 32 }
                Store (0x12345678, FACD)
            }
            ElseIf (STEP == 3)
            {
                Store (0xA1, SMIB)
            }
            ElseIf (STEP == 4)
            {
                Store (0x42, SCMD)
            }
            ElseIf (STEP == 5)
            {
                Store (0x12345678, \_SB.SEG1.PBAR)
            }
            ElseIf (STEP == 6)
            {
                Store (0x11223344, VB00)
            }
            ElseIf (STEP == 7)
            {
                Store (0x00010000, \_SB.PCI0.CRST)
            }
            ElseIf (STEP == 8)
            {
                Store (0x00000007, \_SB.PCI0.MRMB)
            }
            Return (One)
        }
    }

    Method (_PTS, 1, NotSerialized)
    {
        If (Arg0 == 5)
        {
            Store (TICK, Debug)
            Store ("Runtime AML fixture _PTS(5) read timer under Global Lock", Debug)
            PITG = 3
            Store ("Runtime AML fixture PITG write unexpectedly completed", Debug)
        }
    }
#else
#ifdef GULTALL_OVERLAP
    Device (ACX0)
    {
        Name (_HID, "ACPI0003")
        Method (_PSR, 0, NotSerialized)
        {
            Store (TICK, Debug)
            Return (One)
        }
    }
#else
    Name (NVSB, 0x55AA1122)
    OperationRegion (APMC, SystemIO, 0x00B2, 1)
    Field (APMC, ByteAcc, NoLock, Preserve) { SCMD, 8 }

    Device (ACX0)
    {
        Name (_HID, "ACPI0003")
        Method (_PSR, 0, Serialized)
        {
            Store (TICK, Debug)
            OperationRegion (VNVS, SystemMemory, NVSB, 0x20)
            Field (VNVS, DWordAcc, NoLock, Preserve) { MBOX, 32 }
            Store (0x13572468, MBOX)
            Store (0x42, SCMD)
            Return (One)
        }
    }

    Method (_PTS, 1, Serialized)
    {
        If (Arg0 == 5)
        {
            Store (TICK, Debug)
            OperationRegion (VNVS, SystemMemory, NVSB, 0x20)
            Field (VNVS, DWordAcc, NoLock, Preserve) { MBOX, 32 }
            Store (0x24681357, MBOX)
            Store (0x42, SCMD)
            Store ("Runtime AML fixture _PTS(5) read timer under Global Lock", Debug)
        }
    }
#endif
#endif
}

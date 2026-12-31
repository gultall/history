DefinitionBlock ("", "SSDT", 2, "LENOVO", "ADebTabl", 1)
{
#ifdef GULTALL_DEBUG_RAM
    Name (DPTR, 0x01000000)
    Name (EPTR, 0x01010000)
#else
    Name (DPTR, 0xF7010000)
    Name (EPTR, 0xF7020000)
#endif
    Method (MDBG, 1, Serialized)
    {
        OperationRegion (DHDR, SystemMemory, DPTR, 0x20)
#ifdef GULTALL_GLOBAL_LOCK
        Field (DHDR, ByteAcc, Lock, Preserve) { Offset (0x1F), TRUN, 8 }
#else
        Field (DHDR, ByteAcc, NoLock, Preserve) { Offset (0x1F), TRUN, 8 }
#endif
        TRUN = Arg0
        OperationRegion (DEND, SystemMemory, EPTR - One, One)
        Field (DEND, ByteAcc, NoLock, Preserve) { TAIL, 8 }
        TAIL = Arg0
#ifdef GULTALL_DEBUG_DENIED
        OperationRegion (DOUT, SystemMemory, EPTR, One)
        Field (DOUT, ByteAcc, NoLock, Preserve) { PAST, 8 }
        PAST = Arg0
#endif
        Return (Zero)
    }
    Scope (\_SB)
    {
        Device (GPI0)
        {
            Name (_HID, "INTC1085")
            Name (_CRS, ResourceTemplate ()
            {
                Memory32Fixed (ReadWrite, 0xF7000000, 0x1000)
                Memory32Fixed (ReadOnly, 0xF7002000, 0x1000)
            })
        }
        Device (PC00)
        {
            Name (_HID, "PNP0A08")
            Device (XHC0)
            {
                Name (_ADR, 0x00140000)
                OperationRegion (XPCI, PCI_Config, 0, 0x550)
                Field (XPCI, DWordAcc, NoLock, Preserve)
                {
                    XVID, 32,
                    Offset (0x54C),
                    XCMD, 32
                }
            }
            Device (LPCB)
            {
                Name (_ADR, 0x001F0000)
                Device (EC)
                {
                    Name (_HID, "PNP0C09")
                    OperationRegion (ECRG, EmbeddedControl, 0, One)
                    Field (ECRG, ByteAcc, NoLock, Preserve) { DAT0, 8 }
                    Name (RDY0, Zero)
#ifdef GULTALL_PSR_LOCK
                    Device (ACAD)
                    {
                        Name (_HID, "ACPI0003")
                        OperationRegion (PSIO, SystemIO, 0x80, One)
                        Field (PSIO, ByteAcc, Lock, Preserve) { PSST, 8 }
                        Method (QRET, 1, Serialized)
                        {
                            If (Arg0) { Return (One) }
                            Sleep (Zero)
                        }
                        Method (_PSR, 0, Serialized)
                        {
                            Store (PSST, Local0)
                            Store (QRET (Zero), Local1)
                            Store ("Gultall _PSR fixture read completed", Debug)
                            Return ((Local0 | Local1 | One) & One)
                        }
                    }
#endif
                    Method (_REG, 2, NotSerialized)
                    {
                        If (Arg0 == 3) { RDY0 = Arg1 }
                    }
                }
            }
        }
    }
    OperationRegion (GPOW, SystemMemory, 0xF7000150, 0x08)
    Field (GPOW, ByteAcc, NoLock, Preserve) { HOWN, 8, XTRA, 8 }
    OperationRegion (GPST, SystemMemory, 0xF7000240, 0x04)
    Field (GPST, DWordAcc, NoLock, Preserve) { STAT, 32 }
    OperationRegion (GOUT, SystemMemory, 0xF7001000, One)
    Field (GOUT, ByteAcc, NoLock, Preserve) { NEAR, 8 }
    OperationRegion (GORD, SystemMemory, 0xF7002000, One)
    Field (GORD, ByteAcc, NoLock, Preserve) { RONL, 8 }
    OperationRegion (PCFG, SystemMemory, 0xE0000000, 0x04)
    Field (PCFG, WordAcc, NoLock, Preserve) { VEND, 16, DEVI, 16 }
    OperationRegion (XCFG, SystemMemory, 0xE00A0009, One)
    Field (XCFG, ByteAcc, NoLock, Preserve) { XHPI, 8 }
    OperationRegion (XMBO, SystemMemory, 0xE00A0548, 8)
    Field (XMBO, DWordAcc, NoLock, Preserve) { MBST, 32, MBCM, 32 }
    Method (_PTS, 1, NotSerialized)
    {
#ifdef GULTALL_STALL
        While (One) { Sleep (1) }
#else
        If ((Arg0 != 5) || (\_SB.PC00.LPCB.EC.RDY0 != One))
        {
            While (One) { Sleep (1) }
        }
#ifdef GULTALL_EC_TIMEOUT
        Store (\_SB.PC00.LPCB.EC.DAT0, Debug)
#endif
#ifdef GULTALL_GPIO_DENIED
        Store (NEAR, Debug)
#else
        HOWN |= One
        XTRA |= One
        STAT = One
        Store (RONL, Debug)
#endif
#ifdef GULTALL_GPIO_READONLY
        RONL = One
#endif
        If ((VEND != 0x8086) || (DEVI != 0x29C0) || (XHPI != 0x30))
        {
            While (One) { Sleep (1) }
        }
        MBCM = 7
        Store (MBST, Debug)
        MBCM = Zero
        If (\_SB.PC00.XHC0.XVID != 0x000D1B36)
        {
            While (One) { Sleep (1) }
        }
        \_SB.PC00.XHC0.XCMD = Zero
        MDBG (One)
#ifdef GULTALL_ECAM_DENIED
        VEND = Zero
#endif
#endif
    }
}

// AMD AnyAcc sleep fields on ivshmem, with Q35's PM1a event port.
DefinitionBlock ("", "SSDT", 2, "FOREST", "FCHTEST", 1)
{
    OperationRegion (GSMM, SystemMemory, 0xD0000000, 0x1000)
    Field (GSMM, AnyAcc, NoLock, Preserve)
    {
        Offset (0x288), , 1, CLPS, 1,
        Offset (0x2B0), , 2, SLPS, 2,
        Offset (0x3BB), , 6, PWDE, 1
    }
    OperationRegion (P1E0, SystemIO, 0x0600, 0x04)
    Field (P1E0, ByteAcc, NoLock, Preserve)
    {
        , 14, PEWS, 1
    }
    Method (SPTS, 0, Serialized)
    {
        CLPS = One
        SLPS = One
        PEWS = Zero
    }
#ifdef FCH_BAD_WIDTH
    Field (GSMM, DWordAcc, NoLock, Preserve)
    {
        Offset (0x288), WIDE, 32
    }
#endif
#ifdef FCH_BAD_BITS
    Field (GSMM, ByteAcc, NoLock, Preserve)
    {
        Offset (0x288), BYTE, 8
    }
#endif
    // Like WPRM in CK17/CK19, access the 16-bit PMCSR via AnyAcc.
    // The harness verifies the Q35 spare endpoint's capability and D0.
    OperationRegion (PMCR, SystemMemory, 0xE00E00CC, 2)
    Field (PMCR, AnyAcc, NoLock, Preserve) { PMVL, 16 }
    Method (_PTS, 1, Serialized)
    {
        If (Arg0 == 5)
        {
#ifdef FCH_BAD_WIDTH
            WIDE = 0x12345678
#else
#ifdef FCH_BAD_BITS
            BYTE = 0x02
#else
            SPTS ()
            PWDE = One
            PMVL = PMVL & 0x7FFC
            PMVL = PMVL & 0x7FFF
#ifdef BAD_PMCSR
            PMVL = PMVL ^ 0x0100
#endif
#endif
#endif
        }
    }
}

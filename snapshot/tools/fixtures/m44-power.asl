DefinitionBlock ("", "SSDT", 2, "GULTAL", "M44POWER", 1)
{
#ifdef GULTALL_M44_DESKTOP
#ifdef GULTALL_M45E_BATTERY
#define AC_LIMIT 12
#define BAT_LIMIT 24
#else
#define AC_LIMIT 4
#define BAT_LIMIT 10
#endif
#else
#define AC_LIMIT 6
#define BAT_LIMIT 12
    External (\MDBG, MethodObj)
    External (\EPTR, IntObj)
    OperationRegion (AOUT, SystemMemory, \EPTR, One)
    Field (AOUT, ByteAcc, NoLock, Preserve) { PAST, 8 }
#endif
    Scope (\_SB)
    {
#ifdef GULTALL_M44_DESKTOP
        Device (PC00)
        {
            Name (_HID, "PNP0A08")
            Device (LPCB)
            {
                Name (_ADR, 0x001F0000)
                Device (EC)
                {
                    Name (_HID, "PNP0C09")
                }
            }
        }
#endif
        Name (POLL, Zero)
        Device (ADAP)
        {
            Name (_HID, "ACPI0003")
            Method (_PSR, 0, Serialized)
            {
                Increment (POLL)
                If ((POLL <= AC_LIMIT) || (POLL > BAT_LIMIT)) { Return (One) }
                Return (Zero)
            }
        }
        Device (BAT0)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            Name (_STA, 0x0F)
        }
        Device (BAT1)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            Name (_STA, 0x1F)
#ifdef GULTALL_M45E_BATTERY
            Name (ISET, Zero)
#endif
            Name (BIXD, Package (20)
            {
                Zero, Zero, 60000, 0xFFFFFFFF, One, 11000, 5000, 2000,
                Zero, 100000, Zero, Zero, Zero, Zero, One, One,
                "M44", "0", "LION", "Gultall"
            })
            Method (_BIX, 0, NotSerialized)
            {
#ifndef GULTALL_M44_DESKTOP
                PAST = One
#endif
                Return (BIXD)
            }
            Method (_BIF, 0, NotSerialized)
            {
#ifndef GULTALL_M44_DESKTOP
                \MDBG (One)
#endif
#ifdef GULTALL_M45E_BATTERY
                ISET = One
#endif
                Return (Package (13)
                {
                    Zero, 60000, 50000, One, 11000, 5000, 2000, One, One,
                    "M44", "0", "LION", "Gultall"
                })
            }
            Method (_BST, 0, Serialized)
            {
#ifdef GULTALL_M45E_BATTERY
                // The captured ThinkPad's _BST uses the unit set by _BIX/_BIF.
                If (ISET == Zero) { Return (Package (4) { 0, 0xFFFFFFFF, 0xFFFFFFFF, 0xFFFFFFFF }) }
                ISET = Zero
#endif
                If (POLL <= AC_LIMIT) { Return (Package (4) { 2, 5000, 37500, 11000 }) }
#ifdef GULTALL_M44_DESKTOP
                If (POLL <= (AC_LIMIT + 2)) { Return (Package (4) { 1, 5000, 32000, 11000 }) }
#endif
                If (POLL <= BAT_LIMIT) { Return (Package (4) { 5, 5000, 3500, 11000 }) }
                Return (Package (4) { 2, 5000, 0xFFFFFFFF, 11000 })
            }
        }
    }
}

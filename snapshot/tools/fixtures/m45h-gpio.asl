DefinitionBlock ("", "SSDT", 2, "FOREST", "GPIOTEST", 1)
{
    Scope (\_SB)
    {
#ifdef GULTALL_GPIO_ALIAS
        Device (GPI0)
#else
        Device (GPIO)
#endif
        {
#ifdef GULTALL_GPIO_NON_AMDI
            Name (_HID, "PNP0C02")
#else
            Name (_HID, "AMDI0030")
#endif
            Name (_CRS, ResourceTemplate ()
            {
                Interrupt (ResourceConsumer, Level, ActiveLow, Shared) { 7 }
                Memory32Fixed (ReadWrite, 0xD0000040, 0x400)
            })
        }

#include "m45h-gpio-trackpad.asli"
    }

    OperationRegion (VARM, SystemMemory, 0xD0000040, 0x400)
    Field (VARM, DWordAcc, NoLock, Preserve)
    {
        PIN0, 32,
        PIN1, 32,
        Offset (0x20),
        PIN8, 32,
        Offset (0xFC),
        MSTR, 32
    }

    Name (STEP, 0)

    Device (ACX0)
    {
        Name (_HID, "ACPI0003")
        Method (_PSR, 0, Serialized)
        {
            Increment (STEP)
#ifdef GULTALL_GPIO_BIND_PIN8
            If (STEP == 1)
            {
                Store (PIN8, Local0)
            }
#endif
            Local0 = PIN0
#ifdef GULTALL_GPIO_DEBN
            If ((Local0 & 0xFF) == Zero)
            {
                PIN0 = (Local0 | 0x5F)
            }
            Local1 = PIN0
            If ((Local1 & 0xFF) == 0x5F)
            {
                Return (One)
            }
            Return (Zero)
#else
            Return (Local0 & One)
#endif
        }
    }

#ifdef GULTALL_GPIO_S5_DENIED
    Method (_PTS, 1, Serialized)
    {
        If (Arg0 == 5)
        {
            PIN1 = 0x12345678
            Store ("GPIO S5 PIN1 write unexpectedly completed", Debug)
        }
    }
#endif
}

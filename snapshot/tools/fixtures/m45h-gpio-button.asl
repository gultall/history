DefinitionBlock ("", "SSDT", 2, "FOREST", "BTNEVENT", 0x00000001)
{
    Scope (\_SB)
    {
#include "m45h-gpio-trackpad.asli"
        Device (PWRB)
        {
            Name (_HID, EisaId ("PNP0C0C") /* Power Button Device */)
        }

        Device (GPIO)
        {
            Name (_HID, "AMDI0030")
            Name (_CRS, ResourceTemplate ()
            {
                Interrupt (ResourceConsumer, Level, ActiveLow, Shared, ,, )
                {
                    0x00000007,
                }
                Memory32Fixed (ReadWrite,
                    0xD0000040,
                    0x00000400,
                    )
            })
            Name (BASE, ResourceTemplate ()
            {
                GpioInt (Level, ActiveHigh, ExclusiveAndWake, PullNone, 0x0000,
                    "\\_SB.GPIO", 0x00, ResourceConsumer, ,
                    )
                    {
                        0x003D
                    }
            })
            Name (PBTN, ResourceTemplate ()
            {
                GpioInt (Edge, ActiveHigh, ExclusiveAndWake, PullDefault, 0x1388,
#ifdef FOREIGN
                    "\\_SB.PWRB", 0x00, ResourceConsumer, ,
#else
                    "\\_SB.GPIO", 0x00, ResourceConsumer, ,
#endif
                    )
                    {
                        0x0000
                    }
            })
            Method (_AEI, 0, Serialized)
            {
                Return (ConcatenateResTemplate (BASE, PBTN))
            }

            // Model firmware suppressing a wake-related press.
            Name (SKIP, One)
            Method (_EVT, 1, Serialized)
            {
                If ((Arg0 == Zero))
                {
                    If (SKIP)
                    {
                        SKIP = Zero
                    }
                    Else
                    {
                        Notify (\_SB.PWRB, 0x80)
                    }
                }
            }
        }
    }
}

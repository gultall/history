// QEMU SSDT for the AML discovery path. It declares no live I2C controller.
DefinitionBlock ("", "SSDT", 2, "GULTAL", "M20INPUT", 1)
{
    Scope (\_SB)
    {
        Device (PR20)
        {
            Name (_HID, EisaId ("PNP0A08"))
            Name (_SEG, Zero)
            Name (_BBN, Zero)
            Name (_CRS, ResourceTemplate ()
            {
                QWordMemory (ResourceProducer, PosDecode, MinFixed, MaxFixed, NonCacheable, ReadWrite,
                    0, 0x4000000000, 0x7FFFFFFFFF, 0, 0x4000000000)
            })
            Device (LPS0)
            {
                Name (_ADR, 0x00150000)
                Device (TPD0)
                {
                    Name (_HID, "ELAN0685")
                    Name (TRES, ResourceTemplate ()
                    {
                        I2cSerialBusV2 (0, ControllerInitiated, 400000, AddressingMode7Bit,
                            "\\_SB.PR20.LPS0", 0, ResourceConsumer, I2CR, Exclusive)
                        Interrupt (ResourceConsumer, Level, ActiveLow, Exclusive, ,, IRQR)
                        { 0 }
                    })
                    CreateWordField (TRES, I2CR._ADR, ADDR)
                    CreateDWordField (TRES, IRQR._INT, GSI0)
                    Name (HREG, Zero)
                    Method (_INI, 0)
                    {
                        Local0 = Buffer (8192) {}
                        Local0 [8191] = 0x15
                        ADDR = DerefOf (Local0 [8191])
                        GSI0 = 0x11
                        HREG = One
                    }
                    Method (_CRS, 0)
                    {
                        Return (TRES)
                    }
                    Method (_DSM, 4)
                    {
                        If ((Arg0 == ToUUID ("3cdff6f7-4267-4555-ad05-b30a3d8938de")) &&
                            (Arg1 == One) && (Arg2 == One))
                        {
                            Return (HREG)
                        }
                        Return (Zero)
                    }
                }
            }
        }
    }
}

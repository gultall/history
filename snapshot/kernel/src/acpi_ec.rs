//! Polled ACPI EC transactions. The caller owns the controller for the entire
//! transaction. This path supports firmware declaring no Global Lock need.
use crate::{arch, clock};
use gultall_core::Error;

#[derive(Clone, Copy)]
pub(crate) struct Controller {
    command: u16,
    data: u16,
    gpe: u8,
    global_lock: bool,
}

impl Controller {
    /// The ACPI table walker has already validated length and checksum.
    pub(crate) fn from_ecdt(table: &'static [u8]) -> Option<Self> {
        let resources = gultall_core::acpi::ecdt_resources(table)?;
        if !crate::acpi_events::ec_ports_available(resources.data, resources.command) {
            return None;
        }
        crate::system_reports::platform::port(resources.command, 1, "acpi-ec-command");
        crate::system_reports::platform::port(resources.data, 1, "acpi-ec-data");
        Some(Self {
            command: resources.command,
            data: resources.data,
            gpe: resources.gpe,
            global_lock: false,
        })
    }

    /// Bind the standard two single-byte System I/O resources in _CRS order.
    pub(crate) fn from_namespace(data: u16, command: u16, gpe: u8) -> Option<Self> {
        if !crate::acpi_events::ec_ports_available(data, command) {
            return None;
        }
        crate::system_reports::platform::port(command, 1, "acpi-ec-command");
        crate::system_reports::platform::port(data, 1, "acpi-ec-data");
        Some(Self {
            data,
            command,
            gpe,
            global_lock: false,
        })
    }

    pub(crate) fn ports_available(self) -> bool {
        crate::acpi_events::ec_ports_available(self.data, self.command)
    }

    pub(crate) fn overlaps_io(self, port: u16, len: u8) -> bool {
        let end = u32::from(port) + u32::from(len);
        [self.data, self.command]
            .into_iter()
            .any(|ec_port| u32::from(ec_port) >= u32::from(port) && u32::from(ec_port) < end)
    }

    pub(crate) fn with_global_lock(mut self, required: bool) -> Self {
        self.global_lock = required;
        self
    }

    pub(crate) fn gpe(self) -> u8 {
        self.gpe
    }

    /// Non-consuming SCI_EVT check for the power worker.
    pub(crate) fn event_pending(self) -> bool {
        let status = arch::inb(self.command);
        // A floating System I/O bus returns all ones, which is not an
        // asserted SCI_EVT from the firmware controller.
        status != u8::MAX && status & (1 << 5) != 0
    }

    /// Distinguish an idle poll from an actual zero reply to QUERY.
    pub(crate) fn query(self, ceiling: u64) -> Result<Option<u8>, Error> {
        if !self.event_pending() {
            return Ok(None);
        }
        self.exchange(0x84, None, None, ceiling).map(Some)
    }

    pub(crate) fn transfer(
        self,
        address: u8,
        value: Option<u8>,
        ceiling: u64,
    ) -> Result<u8, Error> {
        let command = if value.is_some() { 0x81 } else { 0x80 };
        self.exchange(command, Some(address), value, ceiling)
    }

    fn exchange(
        self,
        command: u8,
        address: Option<u8>,
        value: Option<u8>,
        ceiling: u64,
    ) -> Result<u8, Error> {
        super::aml::with_ec_global_lock(self.global_lock, || {
            self.exchange_locked(command, address, value, ceiling)
        })
    }

    fn exchange_locked(
        self,
        command: u8,
        address: Option<u8>,
        value: Option<u8>,
        ceiling: u64,
    ) -> Result<u8, Error> {
        const OBF: u8 = 1;
        const IBF: u8 = 2;
        let deadline = ceiling.min(clock::monotonic_ns()?.saturating_add(50_000_000));
        let wait = |mask: u8, expected: u8| -> Result<(), Error> {
            loop {
                if clock::monotonic_ns()? >= deadline {
                    return Err(Error::Timeout);
                }
                if arch::inb(self.command) & mask == expected {
                    return Ok(());
                }
                core::hint::spin_loop();
            }
        };
        let write = |port, byte| -> Result<(), Error> {
            arch::outb(port, byte);
            // The controller may take up to one microsecond to assert IBF.
            let settled = clock::monotonic_ns()?.saturating_add(1000);
            if settled >= deadline {
                return Err(Error::Timeout);
            }
            while clock::monotonic_ns()? < settled {
                core::hint::spin_loop();
            }
            wait(IBF, 0)
        };
        // Leave any preexisting response to its owner.
        wait(IBF | OBF, 0)?;
        write(self.command, command)?;
        if let Some(address) = address {
            write(self.data, address)?;
        }
        if let Some(value) = value {
            write(self.data, value)?;
            Ok(0)
        } else {
            wait(IBF | OBF, OBF)?;
            Ok(arch::inb(self.data))
        }
    }
}

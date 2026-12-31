//! A firmware GPIO event can share a controller with the trackpad. Observe
//! the declared input without taking the parent's interrupt or changing
//! the pin. Dispatch AML under the same owner as GPE and EC events.
use super::{Operation, report_button, run};
use crate::i2c_trackpad::event_level;
use gultall_core::acpi::gpio::RisingEdge;

unsafe extern "C" {
    fn gultall_aml_event_input(base: *mut u32, size: *mut u32, debounce: *mut u16) -> u32;
    fn gultall_aml_event_dispatch(pressed: *mut u8) -> u32;
}

pub(super) struct Input {
    base: u32,
    size: u32,
    edge: RisingEdge,
    reports: u8,
    last_high: bool,
    changes: u8,
}

impl Input {
    pub(super) fn discover() -> Option<Self> {
        if !crate::acpi_events::fadt_registers().control_method_button() {
            return None;
        }
        let (mut base, mut size, mut debounce) = (0, 0, 0);
        // SAFETY: worker owns ACPICA and supplies private synchronous outputs.
        let status = run(Operation::Method("_AEI"), 250_000_000, || unsafe {
            gultall_aml_event_input(&mut base, &mut size, &mut debounce)
        });
        if let Err(status) = status {
            crate::klog::public!("ACPI AMDI0030: _AEI unavailable {status:#x}");
            return None;
        }
        if debounce == 0 {
            return None;
        }
        let initial = match event_level(base, size) {
            Ok(sample) => sample,
            Err(reason) => {
                crate::klog::public!("ACPI AMDI0030: _AEI pin 0 unavailable: {reason}");
                return None;
            }
        };
        crate::klog::public!(
            "ACPI AMDI0030: polling _AEI pin 0 initial_high={} debounce={debounce} irq_enabled={} irq_unmasked={}",
            initial.high,
            initial.irq_enabled,
            initial.irq_unmasked
        );
        Some(Self {
            base,
            size,
            edge: RisingEdge::new(initial.high, debounce),
            reports: 0,
            last_high: initial.high,
            changes: 0,
        })
    }

    pub(super) fn poll(&mut self) -> bool {
        let high = match event_level(self.base, self.size) {
            Ok(sample) => sample.high,
            Err(reason) => {
                crate::klog::public!("ACPI AMDI0030: stopped sampling _AEI pin 0: {reason}");
                return false;
            }
        };
        // Distinguish a short pulse from firmware suppressing a notification.
        if self.changes < 4 && self.last_high != high {
            self.last_high = high;
            self.changes += 1;
            crate::klog::public!("ACPI AMDI0030: _AEI pin 0 high={high}");
        }
        if self.edge.sample(high, crate::process::now()) {
            let mut pressed = 0;
            // SAFETY: worker owns ACPICA and supplies a private synchronous output.
            let status = run(Operation::Method("_EVT"), 250_000_000, || unsafe {
                gultall_aml_event_dispatch(&mut pressed)
            });
            let button = status.is_ok() && pressed != 0;
            if self.reports < 4 {
                self.reports += 1;
                crate::klog::public!("ACPI AMDI0030: _EVT(0) status={status:?} button={button}");
            }
            if button {
                report_button();
            }
        }
        true
    }
}

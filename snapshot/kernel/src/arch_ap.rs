//! Native AP INIT/SIPI handoff. The BSP retains all transition resources
//! until every announced CPU acknowledges its own stack, descriptors and root.
use super::*;
use core::ptr::addr_of;
use gultall_core::boot::{Handoff, PAT};

global_asm!(
    include_str!("ap_start.S"),
    pat_lo = const PAT as u32,
    pat_hi = const (PAT >> 32) as u32,
);

unsafe extern "C" {
    static native_ap_start: u8;
    static native_ap_end: u8;
    static native_ap_arguments: u8;
    static native_ap_gdt: u8;
    static native_ap_gdt_base: u8;
    static native_ap_offset: u8;
    static native_ap_long: u8;
}

pub(super) struct Trampoline<'a> {
    handoff: &'a Handoff,
    args: usize,
}

impl<'a> Trampoline<'a> {
    pub(super) fn prepare(handoff: &'a Handoff) -> Self {
        let start = addr_of!(native_ap_start) as usize;
        let end = addr_of!(native_ap_end) as usize;
        let args = addr_of!(native_ap_arguments) as usize - start;
        let gdt = addr_of!(native_ap_gdt) as usize - start;
        let gdt_base = addr_of!(native_ap_gdt_base) as usize - start;
        let jump = addr_of!(native_ap_offset) as usize - start;
        let entry = addr_of!(native_ap_long) as usize - start;
        assert!(end - start <= gultall_core::PAGE as usize);
        assert!(handoff.ap_root <= u32::MAX.into());
        assert!(handoff.trampoline < 0x100000);
        // SAFETY: the handoff reserves the trampoline page until all processors
        // acknowledge. Only the BSP writes it before any INIT/SIPI.
        unsafe {
            memory::access_frame(handoff.trampoline, true, |page| {
                core::ptr::copy_nonoverlapping(start as *const u8, page, end - start);
                page.add(gdt_base)
                    .cast::<u32>()
                    .write_unaligned((handoff.trampoline + gdt as u64) as u32);
                page.add(jump)
                    .cast::<u32>()
                    .write_unaligned((handoff.trampoline + entry as u64) as u32);
            });
        }
        Self { handoff, args }
    }

    pub(super) fn start(&self, cpu: &Cpu) {
        let data = [
            self.handoff.ap_root,
            self.handoff.root,
            cpu.boot_top,
            cpu.self_ptr,
            entered as *const () as u64,
        ];
        // SAFETY: the BSP owns the record until this SIPI. The previous AP
        // acknowledged that it has loaded all record fields before reuse.
        unsafe {
            memory::access_frame(self.handoff.trampoline, true, |page| {
                core::ptr::copy_nonoverlapping(
                    data.as_ptr(),
                    page.add(self.args).cast::<u64>(),
                    data.len(),
                );
            });
        }
        #[cfg(feature = "qualification")]
        STARTUP_WAIT.store(0, Ordering::Release);
        send(cpu.apic, 0xc500);
        delay(10_000_000);
        if !X2APIC.load(Ordering::Relaxed) {
            send(cpu.apic, 0x8500);
        }
        let sipi = 0x4600 | (self.handoff.trampoline >> 12) as u32;
        send(cpu.apic, sipi);
        delay(200_000);
        if cpu.startup.load(Ordering::Acquire) == 0 {
            send(cpu.apic, sipi);
        }
        let deadline = now() + 1_000_000_000;
        while cpu.startup.load(Ordering::Acquire) == 0 {
            #[cfg(feature = "qualification")]
            STARTUP_WAIT.fetch_add(1, Ordering::Release);
            assert!(
                now() < deadline,
                "native APIC {} did not leave trampoline",
                cpu.apic
            );
            core::hint::spin_loop();
        }
    }
}

extern "C" fn entered(cpu: *mut Cpu) -> ! {
    #[cfg(feature = "qualification")]
    {
        while STARTUP_WAIT.load(Ordering::Acquire) < 100 {
            core::hint::spin_loop();
        }
        assert!(!boot::handoff_finished());
    }
    // SAFETY: boot owns this CPU object for the kernel lifetime and all low
    // trampoline arguments have been consumed. No return to the low code.
    unsafe { (*cpu).startup.store(ENTERED, Ordering::Release) };
    cpu_main(cpu)
}

fn now() -> u64 {
    crate::clock::monotonic_ns().expect("native AP startup requires a calibrated clock")
}

fn delay(nanoseconds: u64) {
    let deadline = now() + nanoseconds;
    while now() < deadline {
        core::hint::spin_loop();
    }
}

fn send(destination: u32, command: u32) {
    let deadline = now() + 10_000_000;
    while apic_delivery_pending() {
        assert!(now() < deadline, "native APIC startup IPI delivery timeout");
        core::hint::spin_loop();
    }
    apic_send(destination, command);
}

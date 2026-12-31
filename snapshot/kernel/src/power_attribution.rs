//! Opt-in endpoint sampling for the single-package Raptor Lake-HX P16.
//! No sampling worker, register writes, or device state transitions.
use core::{
    arch::{global_asm, x86_64::__cpuid},
    fmt::{self, Write},
};

use crate::{clock, pci::Function, process, sync::PreemptGuard};

global_asm!(
    ".global m44c_read_msr",
    "m44c_read_msr:",
    "mov ecx, edi",
    ".global m44c_msr_instruction",
    "m44c_msr_instruction:",
    "rdmsr",
    "shl rdx, 32",
    "or rax, rdx",
    "mov [rsi], rax",
    "mov eax, 1",
    "ret",
    ".global m44c_msr_unavailable",
    "m44c_msr_unavailable:",
    "xor eax, eax",
    "ret",
);

unsafe extern "C" {
    fn m44c_read_msr(register: u32, output: *mut u64) -> u32;
    static m44c_msr_instruction: u8;
    static m44c_msr_unavailable: u8;
}

/// Called only for a kernel #GP(0). Resume at the failure return only for the
/// specific read instruction. Other faults retain the normal trap handling.
pub(crate) fn recover_msr_fault(rip: &mut u64) -> bool {
    if *rip != (&raw const m44c_msr_instruction) as u64 {
        return false;
    }
    *rip = (&raw const m44c_msr_unavailable) as u64;
    true
}

fn read_msr(register: u32) -> Option<u64> {
    let mut value = 0;
    // SAFETY: the report selects a fixed set of read-only counters. The
    // assembly writes only this live stack slot and recovers a rejected read.
    let available = unsafe { m44c_read_msr(register, &mut value) };
    (available != 0).then_some(value)
}

pub(crate) fn supported_cpu() -> bool {
    let vendor = __cpuid(0);
    if vendor.eax < 1
        || (vendor.ebx, vendor.edx, vendor.ecx) != (0x756e6547, 0x49656e69, 0x6c65746e)
    {
        return false;
    }
    let signature = __cpuid(1);
    signature.eax & 0x0fff_fff0 == 0x000b_0670
        && signature.edx & (1 << 5) != 0
        && signature.ecx & (1 << 31) == 0
}

fn pm_state(function: Function, expected: Option<u32>) -> Option<u16> {
    let identity = function.read(0);
    if identity as u16 != 0x8086
        || expected.is_some_and(|value| identity != value)
        || function.byte(0x0b) != 0x03
    {
        return None;
    }
    let offset = function.capability(0x01).filter(|&offset| offset <= 0xf8)?;
    let control = function.word(offset + 4);
    (control != u16::MAX).then_some(control & 3)
}

fn optional(out: &mut impl Write, value: Option<u64>) -> fmt::Result {
    match value {
        Some(value) => write!(out, "{value}"),
        None => out.write_str("null"),
    }
}

pub(crate) fn write_snapshot(out: &mut impl Write) -> fmt::Result {
    let (sampled, enabled, counters) = {
        let _cpu = PreemptGuard::new();
        let sampled = process::now();
        let enabled = supported_cpu();
        let counters = [
            0x60d, 0x3f8, 0x3f9, 0x3fa, 0x630, 0x631, 0x632, 0x606, 0x611,
        ]
        .map(|register| enabled.then(|| read_msr(register)).flatten());
        (sampled, enabled, counters)
    };
    write!(
        out,
        "{{\"version\":1,\"sampled_at_ns\":{sampled},\"tsc_hz\":"
    )?;
    optional(out, enabled.then(clock::calibrated_tsc_hz).flatten())?;
    let [c2, c3, c6, c7, c8, c9, c10, units, energy] = counters;
    let dg2 = Function(3 << 16);
    let dg2_state = pm_state(dg2, Some(0x56b0_8086));
    let dg2_timestamp = process::now();
    let dg2_energy = (dg2_state == Some(0))
        .then(|| crate::panel_backlight::dg2_energy(dg2))
        .flatten();
    let mut mwait_cpus = 0;
    let mut mwait_entries = 0u64;
    crate::arch::each_online(|cpu| {
        use core::sync::atomic::Ordering::Relaxed;
        if cpu.idle_mwait.load(Relaxed) {
            mwait_cpus += 1;
            mwait_entries = mwait_entries.saturating_add(cpu.idle_mwait_entries.load(Relaxed));
        }
    });
    write!(
        out,
        ",\"mwait_cpus\":{mwait_cpus},\"mwait_entries\":{mwait_entries}"
    )?;
    for (key, value) in [
        ("package_c2_ticks", c2),
        ("package_c3_ticks", c3),
        ("package_c6_ticks", c6),
        ("package_c7_ticks", c7),
        ("package_c8_ticks", c8),
        ("package_c9_ticks", c9),
        ("package_c10_ticks", c10),
        (
            "package_energy_unit_shift",
            units.map(|raw| (raw >> 8) & 0x1f),
        ),
        ("package_energy_raw", energy.map(|raw| raw & 0xffff_ffff)),
        (
            "integrated_gpu_pci_dstate",
            pm_state(Function(2 << 11), None).map(u64::from),
        ),
        ("dg2_pci_dstate", dg2_state.map(u64::from)),
        ("dg2_sampled_at_ns", dg2_energy.map(|_| dg2_timestamp)),
        (
            "dg2_energy_unit_shift",
            dg2_energy.map(|(shift, _)| u64::from(shift)),
        ),
        (
            "dg2_energy_raw",
            dg2_energy.map(|(_, energy)| u64::from(energy)),
        ),
    ] {
        write!(out, ",\"{key}\":")?;
        optional(out, value)?;
    }
    out.write_str("}\n")
}

//! x86-64 machine boundary. All privileged operations are confined here/entry.S.
use crate::{
    boot,
    memory::{self, Frame},
    sync::Lock,
};
use core::arch::{asm, global_asm};
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, AtomicU64, Ordering};
use gultall_core::Error;
use gultall_core::boot::{APIC_BASE_ADDRESS, APIC_BASE_MSR};

global_asm!(include_str!("entry.S"));

const APIC_ENABLE: u64 = 1 << 11;
const APIC_X2: u64 = 1 << 10;
static X2APIC: AtomicBool = AtomicBool::new(false);
static APIC_PHYS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn local_apic_phys() -> u64 {
    APIC_PHYS.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntropyError {
    Unsupported,
    Unavailable,
}

pub(crate) fn hardware_entropy() -> Result<[u8; 16], EntropyError> {
    use core::arch::x86_64::{__cpuid, _rdrand64_step};

    if __cpuid(1).ecx & (1 << 30) == 0 {
        return Err(EntropyError::Unsupported);
    }
    let mut bytes = [0; 16];
    for chunk in bytes.as_chunks_mut::<8>().0 {
        let mut value = 0;
        // SAFETY: the running CPU advertises RDRAND.
        if !(0..10).any(|_| unsafe { _rdrand64_step(&mut value) } == 1) {
            return Err(EntropyError::Unavailable);
        }
        *chunk = value.to_le_bytes();
    }
    Ok(bytes)
}

pub(crate) fn startup_entropy() -> Option<[u8; 16]> {
    static REPORTED: AtomicBool = AtomicBool::new(false);
    match hardware_entropy() {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            if !REPORTED.swap(true, Ordering::Relaxed) {
                crate::log!("ELF startup entropy unavailable ({error:?}); AT_RANDOM omitted");
            }
            None
        }
    }
}

pub(crate) fn report_boot_cpu() {
    use core::arch::x86_64::__cpuid;

    let signature = __cpuid(1).eax;
    APIC_PHYS.store(rdmsr(APIC_BASE_MSR) & APIC_BASE_ADDRESS, Ordering::Relaxed);
    let base_family = (signature >> 8) & 0xf;
    let mut family = base_family;
    let mut model = (signature >> 4) & 0xf;
    if base_family == 0xf {
        family += (signature >> 20) & 0xff;
    }
    if matches!(base_family, 6 | 0xf) {
        model |= (signature >> 12) & 0xf0;
    }
    let mut brand = [0; 48];
    if __cpuid(0x8000_0000).eax >= 0x8000_0004 {
        for (index, bytes) in brand.as_chunks_mut::<16>().0.iter_mut().enumerate() {
            let leaf = __cpuid(0x8000_0002 + index as u32);
            for (word, dest) in [leaf.eax, leaf.ebx, leaf.ecx, leaf.edx]
                .into_iter()
                .zip(bytes.as_chunks_mut::<4>().0)
            {
                dest.copy_from_slice(&word.to_le_bytes());
            }
        }
    }
    let end = brand.iter().position(|&byte| byte == 0).unwrap_or(48);
    let name = core::str::from_utf8(&brand[..end]).unwrap_or("").trim();
    let name = if name.is_empty() { "unknown" } else { name };
    crate::klog::public!(
        "CPU: {} (family: {:#x}, model: {:#x}, stepping: {:#x})",
        name,
        family,
        model,
        signature & 0xf
    );
}

pub fn outb(port: u16, value: u8) {
    // SAFETY: kernel owns the explicitly selected legacy diagnostic/platform ports.
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack));
    }
}
pub fn inb(port: u16) -> u8 {
    let value;
    // SAFETY: kernel owns the explicitly selected legacy diagnostic/platform ports.
    unsafe {
        asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack));
    }
    value
}
pub fn disable() -> u64 {
    let flags;
    // SAFETY: interrupt state is restored by the caller/RAII guard on this CPU.
    unsafe {
        asm!("pushfq", "pop {}", "cli", out(reg) flags);
    }
    flags
}
pub fn restore(flags: u64) {
    if flags & 512 != 0 {
        // SAFETY: only a saved IF bit is restored; other privileged flags are untouched.
        unsafe {
            asm!("sti", options(nostack));
        }
    }
}
/// True when the current CPU has interrupts enabled and no active preemption guard.
pub fn preemptible() -> bool {
    let flags = disable();
    let ok = flags & 512 != 0 && cpu().preempt.load(Ordering::Relaxed) == 0;
    restore(flags);
    ok
}
pub fn halt() -> ! {
    loop {
        // SAFETY: fatal path cannot return; interrupts remain masked.
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}
pub fn read_cr3() -> u64 {
    let value;
    // SAFETY: reading the active page-table root is privileged but has no side effects.
    unsafe {
        asm!("mov {}, cr3", out(reg) value, options(nomem, nostack));
    }
    value
}
pub fn validate_device_cache() {
    // MMIO selects PAT entry 3 (UC), framebuffer entry 5 (WC), RAM entry 0
    // (WB), as specified by the boot contract. Validate on every CPU before it
    // uses the explicit device apertures.
    // x86-64 targets must advertise PAT before this architectural MSR is read.
    assert!(
        core::arch::x86_64::__cpuid(1).edx & (1 << 16) != 0,
        "PAT required"
    );
    let pat = rdmsr(0x277);
    assert_eq!(pat & 0xff, 6, "PAT entry 0 must be WB");
    assert_eq!((pat >> 24) & 0xff, 0, "PAT entry 3 must be UC");
    assert_eq!((pat >> 40) & 0xff, 1, "PAT entry 5 must be WC");
}
/// Drain write-combining stores made through the loader framebuffer mapping.
pub fn display_fence() {
    // SAFETY: SFENCE is supported by the required x86-64/SSE baseline.
    unsafe {
        asm!("sfence", options(nostack));
    }
}
pub fn activate(root: gultall_core::PhysAddr) {
    // SAFETY: caller owns a valid root with current kernel code/stack mapped. PCID is disabled.
    unsafe {
        asm!("mov cr3, {}", in(reg) root.value(), options(nostack));
    }
}
/// Invalidate a mapping in the active root. Caller excludes migration and proves
/// either boot exclusivity or M3 single-owner/flush-on-departure quiescence.
pub fn invalidate_page(va: u64) {
    // SAFETY: kernel privilege, canonical address, caller has
    // published the PTE and excludes concurrent software hierarchy mutation.
    unsafe {
        asm!("invlpg [{}]", in(reg) va, options(nostack, preserves_flags));
    }
}
fn wrmsr(reg: u32, value: u64) {
    // SAFETY: callers select supported architectural MSRs after CPU feature validation.
    unsafe {
        asm!("wrmsr", in("ecx") reg, in("eax") value as u32, in("edx") (value>>32) as u32, options(nostack));
    }
}
fn rdmsr(reg: u32) -> u64 {
    let lo: u32;
    let hi: u32;
    // SAFETY: callers select supported architectural MSRs after CPU feature validation.
    unsafe {
        asm!("rdmsr", in("ecx") reg, out("eax") lo, out("edx") hi, options(nostack));
    }
    (hi as u64) << 32 | lo as u64
}
#[repr(C, packed)]
pub struct Tss {
    reserved: u32,
    rsp: [u64; 3],
    reserved2: u64,
    ist: [u64; 7],
    reserved3: u64,
    reserved4: u16,
    iomap: u16,
}
impl Tss {
    const fn new() -> Self {
        Self {
            reserved: 0,
            rsp: [0; 3],
            reserved2: 0,
            ist: [0; 7],
            reserved3: 0,
            reserved4: 0,
            iomap: 104,
        }
    }
}

/// Permanently allocated CPU object. Assembly depends on the first four offsets.
#[repr(C)]
pub struct Cpu {
    pub self_ptr: u64,               // gs:0
    pub kernel_top: UnsafeCell<u64>, // gs:8
    pub user_rsp: UnsafeCell<u64>,   // gs:16
    pub scheduler_top: u64,          // gs:24
    pub index: usize,
    pub apic: u32,
    startup: AtomicU8,
    pub next: *mut Cpu,
    pub queue: Lock<crate::task::Queue>,
    pub current: AtomicPtr<crate::task::Task>,
    pub active_root: AtomicU64,
    pub tlb_request: AtomicU64,
    pub tlb_done: AtomicU64,
    pub ticks: AtomicU64,
    timer_quantum: AtomicU64,
    timer_maintenance: AtomicU64,
    timer_period: AtomicU64,
    timer_stopped: AtomicBool,
    pub(crate) observation: crate::system_reports::CpuObservation,
    pub switches: AtomicU64,
    pub idle_count: AtomicU64,
    pub sleep_wakes: AtomicU64,
    #[cfg(feature = "m44c-attribution")]
    pub(crate) idle_mwait: AtomicBool,
    #[cfg(feature = "m44c-attribution")]
    pub(crate) idle_mwait_entries: AtomicU64,
    pub pending: AtomicBool,
    pub preempt: AtomicU64,
    pub ipc_conditions: AtomicU64,
    #[cfg(any(feature = "qualification", feature = "init-tests"))]
    pub process_notification_locks: AtomicU64,
    pub in_interrupt: AtomicBool,
    pub tss: UnsafeCell<Tss>,
    gdt: UnsafeCell<[u64; 7]>,
    pub boot_top: u64,
    pub idle_context: UnsafeCell<u64>,
    pub idle_top: u64,
}
// SAFETY: CPU-owned fields are touched only locally with interrupts masked; shared
// fields use atomics/queue locks; immutable linkage is published before AP startup.
unsafe impl Send for Cpu {}
// SAFETY: shared fields are immutable or atomic/locked; UnsafeCells belong to the
// physical CPU and are accessed only with local interrupts/preemption excluded.
unsafe impl Sync for Cpu {}
const _: () = assert!(
    core::mem::offset_of!(Cpu, self_ptr) == 0
        && core::mem::offset_of!(Cpu, kernel_top) == 8
        && core::mem::offset_of!(Cpu, user_rsp) == 16
        && core::mem::offset_of!(Cpu, scheduler_top) == 24
);
pub static CPUS: AtomicPtr<Cpu> = AtomicPtr::new(core::ptr::null_mut());
pub static CPU_COUNT: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "qualification")]
static STARTUP_WAIT: AtomicU64 = AtomicU64::new(0);
const ENTERED: u8 = 1;
const TIMER_SETUP: u8 = 2;
const ONLINE: u8 = 3;
static BSP: AtomicU64 = AtomicU64::new(0);
static BSP_CPU: AtomicPtr<Cpu> = AtomicPtr::new(core::ptr::null_mut());
#[cfg(feature = "m44c-attribution")]
static MWAIT_REQUESTED: AtomicBool = AtomicBool::new(false);
static PANIC_TRACING: AtomicBool = AtomicBool::new(false);
pub static START: AtomicBool = AtomicBool::new(false);

/// Register state captured at panic-handler entry for emergency serial tracing.
#[derive(Clone, Copy)]
pub struct PanicContext {
    pub rip: u64,
    pub rsp: u64,
    pub rbp: u64,
}

/// Capture RIP, RSP, and RBP at the panic-handler entry point.
#[inline(always)]
pub fn capture_panic_context() -> PanicContext {
    let (rip, rsp, rbp): (u64, u64, u64);
    // SAFETY: reading the current instruction, stack, and frame pointers has no side effects.
    unsafe {
        asm!(
            "lea {rip}, [rip + 0]",
            "mov {rsp}, rsp",
            "mov {rbp}, rbp",
            rip = out(reg) rip,
            rsp = out(reg) rsp,
            rbp = out(reg) rbp,
            options(nomem, nostack, preserves_flags),
        );
    }
    PanicContext { rip, rsp, rbp }
}

fn current_cpu_emergency() -> Option<&'static Cpu> {
    let gs = rdmsr(0xc0000101);
    if gs == 0 {
        return None;
    }
    let mut p = CPUS.load(Ordering::Acquire);
    while !p.is_null() {
        if p as u64 == gs {
            // SAFETY: `p` belongs to the permanent, immutable CPUS list.
            return Some(unsafe { &*p });
        }
        // SAFETY: CPUS nodes and `next` pointers are permanent after publication.
        p = unsafe { (*p).next };
    }
    None
}

fn stack_bounds_for(cpu: Option<&'static Cpu>, rsp: u64) -> Option<(u64, u64)> {
    const CPU_STACK_BYTES: u64 = 4 * gultall_core::PAGE;
    if let Some(c) = cpu {
        // SAFETY: `ist[0]` is written once during cpu_main before interrupts/tasks run.
        let ist_top = unsafe { (*c.tss.get()).ist[0] };
        let candidates = [
            (c.boot_top.saturating_sub(CPU_STACK_BYTES), c.boot_top),
            (
                c.scheduler_top.saturating_sub(CPU_STACK_BYTES),
                c.scheduler_top,
            ),
            (ist_top.saturating_sub(CPU_STACK_BYTES), ist_top),
            (c.idle_top.saturating_sub(CPU_STACK_BYTES), c.idle_top),
        ];
        for (lo, hi) in candidates {
            if lo < hi && (lo..hi).contains(&rsp) {
                return Some((lo, hi));
            }
        }
        let task = c.current.load(Ordering::Acquire);
        if !task.is_null() {
            // SAFETY: `current` points to this CPU's active task; its stack bounds are immutable.
            let (lo, hi) = unsafe { (*task).kernel_stack_bounds() };
            if lo < hi && (lo..hi).contains(&rsp) {
                return Some((lo, hi));
            }
        }
        return None;
    }
    let low = gultall_core::boot::STACK_BASE + gultall_core::PAGE;
    let high = gultall_core::boot::STACK_TOP;
    (low..high).contains(&rsp).then_some((low, high))
}

/// Read a candidate 16-byte frame record `(saved_rbp, return_address)` directly
/// as architectural machine words from a verified mapped stack address.
///
/// # Safety
/// Caller must guarantee that `fp` is 8-byte aligned and `[fp, fp + 16)` lies
/// within this CPU's active, permanently mapped kernel stack. Using inline
/// assembly avoids Rust typed-read initialization preconditions if a damaged
/// frame link lands on uninitialized stack storage or struct padding.
#[inline]
unsafe fn read_stack_frame_words(fp: u64) -> (u64, u64) {
    let next_fp: u64;
    let ret: u64;
    // SAFETY: Caller verified `[fp, fp + 16)` is 8-byte aligned within the
    // active mapped kernel stack; `mov` loads concrete 64-bit architectural
    // values from mapped RAM without writing memory or modifying flags.
    unsafe {
        asm!(
            "mov {next_fp}, [{fp}]",
            "mov {ret}, [{fp} + 8]",
            fp = in(reg) fp,
            next_fp = out(reg) next_fp,
            ret = out(reg) ret,
            options(readonly, nostack, preserves_flags),
        );
    }
    (next_fp, ret)
}

/// Emit a bounded, lock-free, allocation-free panic trace to emergency serial.
pub fn emit_panic_trace(ctx: &PanicContext) {
    if PANIC_TRACING.swap(true, Ordering::AcqRel) {
        return;
    }
    let cpu = current_cpu_emergency();
    if let Some(c) = cpu {
        crate::serial::emergency(format_args!(
            "PANIC_TRACE capture=panic-handler cpu={} apic={} rip={:#018x} rsp={:#018x} rbp={:#018x}\n",
            c.index, c.apic, ctx.rip, ctx.rsp, ctx.rbp
        ));
    } else {
        crate::serial::emergency(format_args!(
            "PANIC_TRACE capture=panic-handler cpu=early rip={:#018x} rsp={:#018x} rbp={:#018x}\n",
            ctx.rip, ctx.rsp, ctx.rbp
        ));
    }
    let Some((stack_lo, stack_hi)) = stack_bounds_for(cpu, ctx.rsp) else {
        crate::serial::emergency(format_args!(
            "PANIC_TRACE_END frames=0 stop=stack-bounds-unavailable\n"
        ));
        return;
    };
    unsafe extern "C" {
        static _text_start: u8;
        static _text_end: u8;
    }
    let bounds = gultall_core::backtrace::Bounds {
        stack_lo,
        stack_hi,
        text_start: core::ptr::addr_of!(_text_start) as u64,
        text_end: core::ptr::addr_of!(_text_end) as u64,
    };
    let mut frames = [0u64; gultall_core::backtrace::MAX_FRAMES];
    let result = gultall_core::backtrace::walk(bounds, ctx.rsp, ctx.rbp, &mut frames, |fp| {
        // SAFETY: `backtrace::walk` proved `fp` is 8-byte aligned, strictly
        // advancing, and `[fp, fp + 16)` lies within this CPU's active mapped stack.
        unsafe { read_stack_frame_words(fp) }
    });
    for (i, &addr) in frames[..result.count].iter().enumerate() {
        crate::serial::emergency(format_args!("PANIC_FRAME #{i} {addr:#018x}\n"));
    }
    if result.rejected_addr != 0 {
        crate::serial::emergency(format_args!(
            "PANIC_TRACE_END frames={} stop={} rejected={:#018x}\n",
            result.count,
            result.stop.as_str(),
            result.rejected_addr
        ));
    } else {
        crate::serial::emergency(format_args!(
            "PANIC_TRACE_END frames={} stop={}\n",
            result.count,
            result.stop.as_str()
        ));
    }
}
pub fn cpu() -> &'static Cpu {
    let p: *const Cpu;
    // SAFETY: all callers run with trusted kernel GS established by entry.S.
    unsafe {
        asm!("mov {}, gs:[0]", out(reg) p, options(nostack, readonly));
        &*p
    }
}
pub(crate) fn is_bootstrap_cpu(cpu: &Cpu) -> bool {
    u64::from(cpu.apic) == BSP.load(Ordering::Relaxed)
}
pub(crate) fn each_online(mut f: impl FnMut(&'static Cpu)) {
    each_cpu(|cpu| {
        if cpu.startup.load(Ordering::Acquire) == ONLINE {
            f(cpu);
        }
    });
}
pub fn each_cpu(mut f: impl FnMut(&'static Cpu)) {
    let mut p = CPUS.load(Ordering::Acquire);
    while !p.is_null() {
        // SAFETY: CPU objects and linkage are permanent and initialized before publication.
        let c = unsafe { &*p };
        f(c);
        p = c.next;
    }
}
pub fn by_index(index: usize) -> &'static Cpu {
    let mut found = None;
    each_cpu(|c| {
        if c.index == index {
            found = Some(c);
        }
    });
    found.expect("invalid dense CPU index")
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Gate {
    low: u16,
    cs: u16,
    ist: u8,
    attrs: u8,
    mid: u16,
    high: u32,
    zero: u32,
}
const EMPTY: Gate = Gate {
    low: 0,
    cs: 8,
    ist: 0,
    attrs: 0x8e,
    mid: 0,
    high: 0,
    zero: 0,
};
static mut IDT: [Gate; 256] = [EMPTY; 256];
#[repr(C, packed)]
struct Descriptor {
    limit: u16,
    base: u64,
}
unsafe extern "C" {
    static vector_table: [u64; 256];
    fn syscall_entry();
    fn cpu_stack_entry(top: u64, c: *mut core::ffi::c_void, root: u64) -> !;
    fn load_gdt(desc: *const Descriptor);
    pub fn restore_context(ctx: u64) -> !;
    pub fn idle_entry() -> !;
    pub fn idle_woke();
}
pub fn init_idt() {
    // SAFETY: immutable assembly table has exactly 256 vector addresses.
    let vectors = unsafe { &vector_table };
    for (i, &p) in vectors.iter().enumerate() {
        // SAFETY: BSP initializes IDT once before any CPU loads it. Vector table is assembly data.
        unsafe {
            core::ptr::addr_of_mut!(IDT)
                .cast::<Gate>()
                .add(i)
                .write(Gate {
                    low: p as u16,
                    mid: (p >> 16) as u16,
                    high: (p >> 32) as u32,
                    ist: if matches!(i, 2 | 8 | 18) { 1 } else { 0 },
                    ..EMPTY
                });
        }
    }
}
pub(crate) const CPU_OBJECT_OFFSET: u64 = 0x40000;
const CPU_BOOT_STACK_TOP: u64 = 5 * gultall_core::PAGE;

pub fn prepare_cpus(topology: &gultall_core::acpi::Madt<'_>) -> Result<(), Error> {
    #[cfg(feature = "m44c-attribution")]
    if crate::power_profile::mwait() {
        let product = crate::smbios::identity().product_name;
        let supported = product.is_some_and(|name| name.bytes() == b"21FACTO1WW");
        MWAIT_REQUESTED.store(supported, Ordering::Release);
        if !supported {
            crate::klog::public!(
                "Boot warning: mwait unsupported on this platform; using default (off)"
            );
        }
    }
    let count = topology.cpu_count();
    if count == 0 {
        return Err(Error::Invalid);
    }
    if count > memory::temporary::CPU_CAPACITY {
        crate::klog::public!(
            "CPU inventory requires {count} temporary mapping pairs, exceeds capacity {}",
            memory::temporary::CPU_CAPACITY
        );
        return Err(Error::Unsupported);
    }
    let mut scratch = memory::BootScratch::new(count * core::mem::size_of::<u32>())?;
    // SAFETY: BootScratch owns this page-aligned, zero-initialized storage.
    let apics =
        unsafe { core::slice::from_raw_parts_mut(scratch.as_mut_ptr().cast::<u32>(), count) };
    topology.cpu_ids(apics)?;

    // Physical IOAPIC and MSI delivery use an 8-bit destination without interrupt
    // remapping. Keep the lowest APIC ID at index zero for device drivers.
    if apics[0] >= u32::from(u8::MAX) {
        crate::klog::public!("CPU inventory lacks an addressable device interrupt target");
        return Err(Error::Unsupported);
    }
    let x2apic = topology.needs_x2apic() || rdmsr(APIC_BASE_MSR) & APIC_X2 != 0;
    X2APIC.store(x2apic, Ordering::Relaxed);
    if !x2apic && topology.local_apic_address().value() != local_apic_phys() {
        crate::klog::public!(
            "Local APIC address mismatch: MADT={:#x} hardware={:#x}",
            topology.local_apic_address().value(),
            local_apic_phys()
        );
        return Err(Error::Invalid);
    }
    let bsp = setup_local_apic()?;
    if apics.binary_search(&bsp).is_err() {
        crate::klog::public!("Bootstrap processor APIC ID {bsp} is missing from MADT");
        return Err(Error::Invalid);
    }
    let mode = if x2apic { "x2apic" } else { "xapic" };
    crate::klog::public!("CPU_INVENTORY discovered={count} bsp={bsp} mode={mode}");
    let mut head = core::ptr::null_mut();
    let mut bootstrap = core::ptr::null_mut();
    for (i, &apic) in apics.iter().enumerate().rev() {
        let frame = Frame::alloc()?;
        assert!(core::mem::size_of::<Cpu>() <= 4096);
        let base = 0xffffc00000000000 + i as u64 * 0x100000;
        let object = base + CPU_OBJECT_OFFSET;
        memory::permanent_map(object, frame)?;
        let p = object as *mut Cpu;
        let mut tops = [0u64; 4];
        for (n, top) in tops.iter_mut().enumerate() {
            let start = base + n as u64 * 0x10000;
            for j in 1..=4 {
                memory::permanent_map(start + j * 4096, Frame::alloc()?)?;
            }
            *top = start + CPU_BOOT_STACK_TOP;
        }
        // SAFETY: frame is private, aligned storage; ownership becomes permanent after init.
        unsafe {
            p.write(Cpu {
                self_ptr: p as u64,
                kernel_top: UnsafeCell::new(tops[0]),
                user_rsp: UnsafeCell::new(0),
                scheduler_top: tops[1],
                index: i,
                apic,
                startup: AtomicU8::new(0),
                next: head,
                queue: Lock::new(crate::task::Queue::new()),
                current: AtomicPtr::new(core::ptr::null_mut()),
                active_root: AtomicU64::new(0),
                tlb_request: AtomicU64::new(0),
                tlb_done: AtomicU64::new(0),
                ticks: AtomicU64::new(0),
                timer_quantum: AtomicU64::new(u64::MAX),
                timer_maintenance: AtomicU64::new(0),
                timer_period: AtomicU64::new(0),
                timer_stopped: AtomicBool::new(false),
                observation: crate::system_reports::CpuObservation::new(),
                switches: AtomicU64::new(0),
                idle_count: AtomicU64::new(0),
                sleep_wakes: AtomicU64::new(0),
                #[cfg(feature = "m44c-attribution")]
                idle_mwait: AtomicBool::new(false),
                #[cfg(feature = "m44c-attribution")]
                idle_mwait_entries: AtomicU64::new(0),
                pending: AtomicBool::new(false),
                preempt: AtomicU64::new(0),
                ipc_conditions: AtomicU64::new(0),
                #[cfg(any(feature = "qualification", feature = "init-tests"))]
                process_notification_locks: AtomicU64::new(0),
                in_interrupt: AtomicBool::new(false),
                tss: UnsafeCell::new(Tss::new()),
                gdt: UnsafeCell::new([0; 7]),
                boot_top: tops[0],
                idle_context: UnsafeCell::new(0),
                idle_top: tops[3],
            });
        }
        if apic == bsp {
            bootstrap = p;
        }
        head = p;
    }
    // The temporary inventory must be unmapped while the boot root is private.
    drop(scratch);
    BSP.store(bsp.into(), Ordering::Relaxed);
    BSP_CPU.store(bootstrap, Ordering::Release);
    CPU_COUNT.store(count as u64, Ordering::Release);
    CPUS.store(head, Ordering::Release);
    Ok(())
}

#[path = "arch_ap.rs"]
mod native_ap;

pub fn start_cpus() -> ! {
    let count = CPU_COUNT.load(Ordering::Acquire);
    crate::klog::public!("BOOT SMP: releasing {} secondary processors", count - 1);
    let native = native_ap::Trampoline::prepare(boot::handoff());
    each_cpu(|cpu| {
        if !is_bootstrap_cpu(cpu) {
            native.start(cpu);
        }
    });
    let bsp = BSP_CPU.load(Ordering::Acquire);
    assert!(!bsp.is_null());
    // SAFETY: the entry installs the owned root and bootstrap stack and never returns.
    unsafe {
        cpu_stack_entry(
            (*bsp).boot_top,
            bsp.cast(),
            memory::ROOT.load(Ordering::Acquire),
        );
    }
}
#[unsafe(no_mangle)]
extern "C" fn cpu_main(c: *mut Cpu) -> ! {
    disable();
    // SAFETY: unique CPU-local initialization occurs before online release. Interrupts are disabled.
    unsafe {
        let c = &*c;
        c.startup.store(ENTERED, Ordering::Relaxed);
        let features = core::arch::x86_64::__cpuid(1);
        let ext = core::arch::x86_64::__cpuid(0x80000001);
        assert!(
            features.edx & (1 << 9) != 0
                && features.edx & (1 << 24) != 0
                && features.edx & (1 << 25) != 0
                && features.edx & (1 << 26) != 0
        );
        assert!(
            ext.edx & (1 << 20) != 0 && ext.edx & (1 << 11) != 0,
            "NX/SYSCALL required"
        );
        let cr0: u64;
        let cr4: u64;
        asm!("mov {}, cr0",out(reg) cr0);
        asm!("mov {}, cr4",out(reg) cr4);
        asm!("mov cr0, {}",in(reg) ((cr0 | (1<<16) | (1<<1)) & !((1<<2)|(1<<3))));
        asm!("mov cr4, {}",in(reg) ((cr4 | (1<<9)|(1<<10)) & !((1<<18)|(1<<17)|(1<<16))));
        wrmsr(0xc0000080, rdmsr(0xc0000080) | 0x801);
        validate_device_cache();
        activate(gultall_core::PhysAddr::new(memory::ROOT.load(Ordering::Acquire)).unwrap());
        invalidate_page(boot::handoff().trampoline);
        asm!("xor eax, eax", "mov gs, ax", out("eax") _);
        wrmsr(0xc0000101, c.self_ptr);
        wrmsr(0xc0000102, 0);
        (*c.tss.get()).rsp[0] = c.boot_top;
        (*c.tss.get()).ist[0] = c.scheduler_top + 0x10000;
        (*c.gdt.get())[1] = 0x00af9a000000ffff;
        (*c.gdt.get())[2] = 0x00cf92000000ffff;
        (*c.gdt.get())[3] = 0x00cff2000000ffff;
        (*c.gdt.get())[4] = 0x00affa000000ffff;
        let t = c.tss.get() as u64;
        (*c.gdt.get())[5] = 103 | ((t & 0xffffff) << 16) | (0x89 << 40) | (((t >> 24) & 255) << 56);
        (*c.gdt.get())[6] = t >> 32;
        load_gdt(&Descriptor {
            limit: 55,
            base: (*c.gdt.get()).as_ptr() as u64,
        });
        asm!("ltr ax",in("ax") 40u16);
        let idtr = Descriptor {
            limit: 4095,
            base: core::ptr::addr_of!(IDT) as u64,
        };
        asm!("lidt [{}]",in(reg) &idtr,options(readonly,nostack));
        wrmsr(0xc0000081, (8u64 << 32) | (0x10u64 << 48));
        wrmsr(0xc0000082, syscall_entry as *const () as u64);
        wrmsr(0xc0000084, 0x47700); // IF/TF/DF/AC/NT cleared on SYSCALL.
        assert_eq!(
            setup_local_apic().expect("CPU local APIC setup failed"),
            c.apic
        );
        apic_write(0xf0, 0x1ff);
        apic_write(0x80, 0);
        apic_write(0x350, 1 << 16);
        apic_write(0x360, 1 << 16);
    }
    let bsp = is_bootstrap_cpu(cpu());
    cpu().startup.store(TIMER_SETUP, Ordering::Relaxed);
    if bsp {
        crate::klog::public!("BOOT SMP: calibrating bootstrap processor timer");
    }
    timer_init();
    #[cfg(feature = "m44c-attribution")]
    {
        let enabled = mwait_available();
        if MWAIT_REQUESTED.load(Ordering::Acquire) && !enabled {
            crate::klog::public!(
                "Boot warning: mwait unsupported on CPU {}; using default (off)",
                cpu().index
            );
        }
        cpu().idle_mwait.store(enabled, Ordering::Relaxed);
    }
    // This release also acknowledges the last loader reference: execution is on
    // owned stack/root/GDT/IDT/TSS, and no entry-path return is possible.
    cpu().observation.initialize(cpu().apic, bsp);
    cpu().startup.store(ONLINE, Ordering::Release);
    let mut startup_polls = 0u64;
    while !START.load(Ordering::Acquire) {
        if bsp {
            let mut online = 0;
            each_cpu(|c| {
                if c.startup.load(Ordering::Acquire) == ONLINE {
                    online += 1;
                }
            });
            startup_polls += 1;
            #[cfg(feature = "qualification")]
            STARTUP_WAIT.store(startup_polls, Ordering::Release);
            if startup_polls == 1_000_000 && online < CPU_COUNT.load(Ordering::Acquire) {
                each_cpu(|c| match c.startup.load(Ordering::Acquire) {
                    ONLINE => {}
                    phase => crate::klog::public!(
                        "BOOT SMP: APIC {} pending at {}",
                        c.apic,
                        match phase {
                            ENTERED => "kernel entry",
                            TIMER_SETUP => "timer setup",
                            _ => "loader entry",
                        }
                    ),
                });
            }
            assert!(
                startup_polls < 100_000_000,
                "CPU startup timed out: discovered={} online={}",
                CPU_COUNT.load(Ordering::Relaxed),
                online
            );
            if online == CPU_COUNT.load(Ordering::Acquire) {
                crate::klog::public!(
                    "BOOT SMP: all {} processors online, reclaiming loader memory",
                    online
                );
                memory::reclaim_loader();
                crate::klog::public!("CPUS discovered={} online={}", online, online);
                #[cfg(feature = "qualification")]
                crate::log!(
                    "TEST boot-handoff PASS delayed-aps={} poisoned=1\n",
                    online - 1
                );
                #[cfg(feature = "panic-trace-test")]
                crate::panic_trace_test();
                crate::task::boot_workloads().expect("initial workloads unavailable");
                START.store(true, Ordering::Release);
            }
            // A single observer maintains PM-counter wraps. Secondary CPUs
            // waiting for publication have no clock work and stay off its lock.
            crate::pm_timer::tick();
        }
        core::hint::spin_loop();
    }
    crate::task::start()
}

#[cfg(feature = "m44c-attribution")]
fn mwait_available() -> bool {
    use core::arch::x86_64::__cpuid;
    if !MWAIT_REQUESTED.load(Ordering::Acquire)
        || !crate::pm_timer::available()
        || !crate::power_attribution::supported_cpu()
        || __cpuid(0).eax < 6
        || __cpuid(1).ecx & (1 << 3) == 0
    {
        return false;
    }
    let monitor = __cpuid(5);
    // Require interrupt break, the target ACPI hint's advertised substate,
    // and a local APIC timer that continues to run through deep idle.
    monitor.ecx & 3 == 3 && monitor.edx >> 28 != 0 && __cpuid(6).eax & (1 << 2) != 0
}
fn setup_local_apic() -> Result<u32, Error> {
    let current = rdmsr(APIC_BASE_MSR);
    if X2APIC.load(Ordering::Relaxed) {
        if core::arch::x86_64::__cpuid(1).ecx & (1 << 21) == 0 {
            crate::klog::public!("CPU inventory requires unavailable x2APIC support");
            return Err(Error::Unsupported);
        }
        // The disabled state can only transition through xAPIC to x2APIC.
        if current & APIC_ENABLE == 0 {
            wrmsr(APIC_BASE_MSR, current | APIC_ENABLE);
        }
        if current & APIC_X2 == 0 {
            wrmsr(APIC_BASE_MSR, current | APIC_ENABLE | APIC_X2);
        }
        Ok(apic_read(0x20))
    } else {
        if current & APIC_X2 != 0 {
            return Err(Error::Unsupported);
        }
        let configured = (current & !APIC_BASE_ADDRESS) | local_apic_phys() | APIC_ENABLE;
        if current != configured {
            wrmsr(APIC_BASE_MSR, configured);
        }
        Ok(apic_read(0x20) >> 24)
    }
}

pub fn apic_write(reg: u64, value: u32) {
    if X2APIC.load(Ordering::Relaxed) {
        wrmsr(0x800 + (reg >> 4) as u32, u64::from(value));
        return;
    }
    // SAFETY: permanent uncacheable mapping targets the validated local xAPIC aperture.
    unsafe {
        ((memory::MMIO + reg) as *mut u32).write_volatile(value);
    }
}
fn apic_read(reg: u64) -> u32 {
    if X2APIC.load(Ordering::Relaxed) {
        return rdmsr(0x800 + (reg >> 4) as u32) as u32;
    }
    // SAFETY: same validated xAPIC mapping as apic_write.
    unsafe { ((memory::MMIO + reg) as *const u32).read_volatile() }
}

fn apic_delivery_pending() -> bool {
    !X2APIC.load(Ordering::Relaxed) && apic_read(0x300) & (1 << 12) != 0
}

fn apic_send(destination: u32, command: u32) {
    if X2APIC.load(Ordering::Relaxed) {
        // SAFETY: fence the published payload before the nonserializing x2APIC WRMSR.
        unsafe { asm!("mfence", "lfence", options(nostack, preserves_flags)) };
        wrmsr(0x830, (u64::from(destination) << 32) | u64::from(command));
    } else {
        assert!(destination < u32::from(u8::MAX));
        apic_write(0x310, destination << 24);
        apic_write(0x300, command);
    }
}

pub fn eoi() {
    apic_write(0xb0, 0);
}
/// Notify the clockevent owner of a newly earlier deadline. The caller has
/// already released the timer condition, so delivery can reenter it.
pub(crate) fn kick_clockevent() {
    let target = BSP_CPU.load(Ordering::Acquire);
    // SAFETY: the bootstrap CPU object is permanent and published before
    // software deadline users can run.
    let target = unsafe { target.as_ref() }.expect("clockevent owner unavailable");
    let flags = disable();
    if is_bootstrap_cpu(cpu()) {
        rearm_clockevent(!current_cpu_idle());
    } else {
        ipi(target);
    }
    restore(flags);
}

fn current_cpu_idle() -> bool {
    cpu().current.load(Ordering::Relaxed).is_null()
}

pub fn ipi(c: &Cpu) {
    let flags = disable();
    let mut ready = false;
    for _ in 0..1_000_000 {
        if !apic_delivery_pending() {
            ready = true;
            break;
        }
        core::hint::spin_loop();
    }
    assert!(ready, "APIC IPI delivery timed out");
    apic_send(c.apic, 0x41);
    restore(flags);
}
/// BSP-only early-boot presentation delay (~1 s). No timer interrupt or scheduler
/// exists yet, so use the same PIT channel-2 reference as LAPIC calibration.
/// Restore speaker/gate state even on timeout; a broken reference skips the
/// cosmetic pause. Never used after AP release or for runtime waiting.
#[cfg(any(feature = "qualification", feature = "boot-panic-test"))]
pub fn boot_splash_pause() -> bool {
    let old = inb(0x61);
    let mut complete = true;
    for _ in 0..20 {
        outb(0x61, old & !3);
        outb(0x43, 0xb0);
        let count = 59659u16.to_le_bytes(); // ~50 ms at 1.193182 MHz
        outb(0x42, count[0]);
        outb(0x42, count[1]);
        outb(0x61, (old & !2) | 1);
        let mut done = false;
        for _ in 0..20_000_000 {
            if inb(0x61) & 0x20 != 0 {
                done = true;
                break;
            }
            core::hint::spin_loop();
        }
        if !done {
            complete = false;
            break;
        }
    }
    outb(0x61, old);
    complete
}

static CALIBRATE: Lock<()> = Lock::new(());
const APIC_TIMER_LVT: u64 = 0x320;
const APIC_TIMER_COUNT: u64 = 0x380;
const TIMER_VECTOR: u32 = 0x40;
const PERIODIC_TIMER: u32 = (1 << 17) | TIMER_VECTOR;
const QUANTUM_NS: u64 = 10_000_000;
// A 24-bit ACPI PM counter has a 2.34 s half-wrap. The BSP wakes well
// within that bound, including when the whole system has no runnable work.
const MAINTENANCE_NS: u64 = 250_000_000;

pub(crate) fn idle_deadline_enabled() -> bool {
    crate::power_profile::idle_deadline()
}

/// IRQs must be masked. APs preserve their running periodic scheduler tick.
/// The BSP owns the separate one-shot deadline service even when every AP
/// sleeps. An old pending vector may still dispatch after reprogramming.
pub(crate) fn rearm_clockevent(running: bool) {
    if !idle_deadline_enabled() {
        return;
    }
    let c = cpu();
    if running {
        c.observation.exit_idle(crate::process::now);
    } else {
        c.observation.enter_idle(crate::process::now);
    }
    let period = c.timer_period.load(Ordering::Relaxed);
    if !is_bootstrap_cpu(c) {
        if c.timer_stopped.swap(!running, Ordering::Relaxed) == running {
            apic_write(APIC_TIMER_COUNT, if running { period as u32 } else { 0 });
        }
        return;
    }

    let now = crate::process::now();
    let next_quantum = c.timer_quantum.load(Ordering::Relaxed);
    let quantum = if !running {
        u64::MAX
    } else if next_quantum == u64::MAX {
        now.saturating_add(QUANTUM_NS)
    } else {
        next_quantum
    };
    c.timer_quantum.store(quantum, Ordering::Relaxed);
    let maintenance = c
        .timer_maintenance
        .load(Ordering::Relaxed)
        .min(now.saturating_add(if crate::i8042::timer_pending() {
            QUANTUM_NS
        } else {
            MAINTENANCE_NS
        }));
    c.timer_maintenance.store(maintenance, Ordering::Relaxed);
    let at = quantum
        .min(maintenance)
        .min(crate::process::next_clockevent());
    let delay = at.saturating_sub(now).min(MAINTENANCE_NS);
    let count = (delay * period)
        .div_ceil(QUANTUM_NS)
        .clamp(1, u64::from(u32::MAX));
    apic_write(APIC_TIMER_COUNT, count as u32);
}

/// Consume BSP clockevent work based on actual monotonic time. A timer
/// firing early after calibration drift is rearmed for the remaining delay.
pub(crate) fn clockevent_interrupt() -> bool {
    let c = cpu();
    let now = crate::process::now();
    let sampled = now >= c.timer_quantum.load(Ordering::Relaxed);
    if sampled {
        c.timer_quantum
            .store(now.saturating_add(QUANTUM_NS), Ordering::Relaxed);
    }
    if now >= c.timer_maintenance.load(Ordering::Relaxed) {
        crate::pm_timer::tick();
        crate::i8042::tick();
        c.timer_maintenance
            .store(now.saturating_add(MAINTENANCE_NS), Ordering::Relaxed);
    }
    crate::process::clockevent(now);
    sampled
}

fn timer_init() {
    // PIT channel 2 is a 1.193182 MHz platform reference; serialize its calibration.
    let _g = CALIBRATE.lock();
    apic_write(0x3e0, 3);
    apic_write(0x320, 1 << 16);
    apic_write(0x380, u32::MAX);
    let old = inb(0x61);
    outb(0x61, old & !3);
    outb(0x43, 0xb0);
    outb(0x42, 0x9c);
    outb(0x42, 0x2e); // ~10 ms one-shot
    outb(0x61, (old & !2) | 1);
    let mut done = false;
    for _ in 0..20_000_000 {
        if inb(0x61) & 0x20 != 0 {
            done = true;
            break;
        }
        core::hint::spin_loop();
    }
    assert!(done, "PIT calibration timed out");
    let elapsed = u32::MAX - apic_read(0x390);
    assert!(elapsed > 0, "APIC timer unavailable");
    outb(0x61, old);
    cpu()
        .timer_period
        .store(u64::from(elapsed), Ordering::Relaxed);
    let bsp_clockevent = idle_deadline_enabled() && is_bootstrap_cpu(cpu());
    if bsp_clockevent {
        crate::klog::public!("M44c timer: BSP one-shot deadline service, AP ticks stop while idle");
    }
    apic_write(
        APIC_TIMER_LVT,
        if bsp_clockevent {
            TIMER_VECTOR
        } else {
            PERIODIC_TIMER
        },
    );
    apic_write(APIC_TIMER_COUNT, elapsed);
}
pub fn set_kernel_top(top: u64) {
    // SAFETY: local CPU, interrupts masked; packed TSS RSP0 uses unaligned write.
    unsafe {
        let c = cpu();
        c.kernel_top.get().write(top);
        core::ptr::addr_of_mut!((*c.tss.get()).rsp)
            .cast::<u64>()
            .write_unaligned(top);
    }
}
pub fn exit_qemu(success: bool) {
    // The explicit early-panic test keeps QEMU alive for framebuffer capture.
    if !cfg!(feature = "boot-panic-test") {
        outb(0xf4, if success { 0x10 } else { 0x11 });
    }
}

/// Qualification-only shorter quantum: use the already calibrated local LAPIC
/// count so a small low-memory teardown is guaranteed an observable timer window.
#[cfg(feature = "qualification")]
pub fn qualification_quantum(count: Option<u32>) -> u32 {
    let _guard = crate::sync::PreemptGuard::new();
    let old = apic_read(0x380);
    apic_write(0x380, count.unwrap_or((old / 100).max(1)));
    old
}

/// Ordered local TSC sample. Source suitability (rate and shared epoch) belongs
/// to the clock subsystem, not callers of this platform instruction.
pub fn tsc() -> u64 {
    let lo: u32;
    let hi: u32;
    // SAFETY: x86-64 baseline has TSC/SSE2; fences bound the sample observation.
    unsafe {
        asm!("lfence", "rdtsc", "lfence", out("eax") lo, out("edx") hi, options(nostack));
    }
    (u64::from(hi) << 32) | u64::from(lo)
}
pub fn outl(port: u16, value: u32) {
    // SAFETY: boot PCI enumerator exclusively owns the configuration ports.
    unsafe {
        asm!("out dx, eax", in("dx") port, in("eax") value, options(nomem, nostack));
    }
}
pub fn inl(port: u16) -> u32 {
    let value: u32;
    // SAFETY: paired boot PCI configuration transaction, or owned platform port.
    unsafe {
        asm!("in eax, dx", in("dx") port, out("eax") value, options(nomem, nostack));
    }
    value
}

pub fn outw(port: u16, value: u16) {
    // SAFETY: boot PCI enumerator owns this configuration transaction.
    unsafe {
        asm!("out dx, ax", in("dx") port, in("ax") value, options(nomem, nostack));
    }
}

pub fn inw(port: u16) -> u16 {
    let value: u16;
    // SAFETY: the AML OSL validates the width and complete SystemIO range.
    unsafe {
        asm!("in ax, dx", in("dx") port, out("ax") value, options(nomem, nostack));
    }
    value
}

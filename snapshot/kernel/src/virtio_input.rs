//! Modern virtio PCI input, boot-discovered keyboards and relative pointers. IRQs only mask a source
//! and wake its permanent worker. DMA ownership lives until reboot or proven
//! reset; a failed reset quarantines the backing. No subscriber work in IRQs.
use crate::{
    arch, clock, device, filesystem,
    fs_ref::Strong,
    heap::Owned,
    input,
    memory::dma_page::DmaPage,
    pci::{Function, Region},
    sync::Lock,
    task::{self, Task, WakeBatch},
    vfs::AccessContext,
};
use core::{
    cell::UnsafeCell,
    ptr,
    sync::atomic::{AtomicPtr, Ordering, fence},
};
use gultall_core::Error;
const BUDGET: usize = 64; // Funded transport/report policy, not a device/open limit.
static PENDING: Lock<Option<Owned<Hardware>>> = Lock::new(None);
// Indexed by architectural interrupt vector; never repurposed during this boot.
static ROUTES: [AtomicPtr<Hardware>; 256] = [const { AtomicPtr::new(ptr::null_mut()) }; 256];
struct Irq {
    pending: bool,
    waiter: *mut Task,
}
// SAFETY: permanent worker lifetime, access only under its IRQ lock.
unsafe impl Send for Irq {}
struct Registration {
    namespace: &'static crate::vfs::Namespace,
    parent: crate::vfs::Location,
    name: [u8; 28],
    len: usize,
}
struct Hardware {
    next: Option<Owned<Hardware>>,
    function: Function,
    common: Region,
    config_generation: u8,
    notify: Region,
    msix: Region,
    msix_cap: u16,
    notify_offset: u64,
    descriptors: DmaPage,
    available: DmaPage,
    used: DmaPage,
    events: DmaPage,
    capacity: u16,
    pointer: bool,
    wheel_gear_caps: u8,
    irq: Lock<Irq>,
    worker: AtomicPtr<Task>,
    device: Option<Strong<device::Device>>,
    registration: Option<Registration>,
    #[cfg(feature = "qualification")]
    paused: core::sync::atomic::AtomicBool,
    #[cfg(feature = "qualification")]
    failed: core::sync::atomic::AtomicBool,
    used_index: UnsafeCell<u16>,
    available_index: UnsafeCell<u16>,
}
// SAFETY: all mutable runtime ring bookkeeping belongs to the sole worker;
// IRQ context touches only the IRQ lock and MSI-X mask. Regions are permanent.
unsafe impl Send for Hardware {}
// SAFETY: same worker/IRQ partition; publication precedes DRIVER_OK.
unsafe impl Sync for Hardware {}
pub fn probe(f: Function) -> Result<(), Error> {
    clock::monotonic_ns()?;
    let crate::virtio_pci::Pci {
        common,
        config,
        notify,
        msix,
        notify_multiplier,
        msix_cap,
    } = crate::virtio_pci::discover(f, 136)?;
    common.w8(20, 0);
    let mut reset = false;
    for _ in 0..100_000 {
        if common.r8(20) == 0 {
            reset = true;
            break;
        }
        core::hint::spin_loop();
    }
    if !reset {
        return Err(Error::Timeout);
    }
    common.w8(20, 1 | 2);
    crate::virtio_pci::negotiate_direct_dma(f, common, |_| Ok(0))?;
    // Classify from EV_BITS for EV_KEY and EV_REL, independent of device name.
    config.w8(0, 0x11);
    config.w8(1, 1);
    fence(Ordering::SeqCst);
    let size = usize::from(config.r8(2));
    if size > 128 {
        return Err(Error::Invalid);
    }
    let mut caps = [0u8; input::KEY_BYTES];
    for (i, b) in caps.iter_mut().enumerate().take(size.min(input::KEY_BYTES)) {
        *b = config.r8(8 + i as u64);
    }
    config.w8(1, input::REL as u8);
    fence(Ordering::SeqCst);
    let size = usize::from(config.r8(2));
    if size > 128 {
        return Err(Error::Invalid);
    }
    let mut relative = [0; 2];
    for (i, b) in relative.iter_mut().enumerate().take(size) {
        *b = config.r8(8 + i as u64);
    }
    let gear_caps = caps[0x150 / 8];
    let axes = gultall_core::input::virtio_axes(&mut caps, &relative)?;
    let pointer = axes != 0;
    common.w16(22, 0);
    let max = common.r16(24);
    if max == 0 {
        return Err(Error::Unsupported);
    }
    let capacity = max.min(BUDGET as u16);
    if !capacity.is_power_of_two() {
        return Err(Error::Invalid);
    }
    let notify_offset = u64::from(common.r16(30))
        .checked_mul(u64::from(notify_multiplier))
        .ok_or(Error::Invalid)?;
    if notify_offset.checked_add(2).is_none_or(|n| n > notify.len) {
        return Err(Error::Invalid);
    }
    let source = if pointer {
        input::Source::pointer(caps, axes)?
    } else {
        input::Source::new(caps)?
    };
    let device = device::Device::keyboard(source).map_err(|_| Error::Exhausted)?;
    let mut hw = Owned::new(Hardware {
        next: None,
        function: f,
        common,
        config_generation: common.r8(21),
        notify,
        msix,
        msix_cap,
        notify_offset,
        descriptors: DmaPage::alloc()?,
        available: DmaPage::alloc()?,
        used: DmaPage::alloc()?,
        events: DmaPage::alloc()?,
        capacity,
        pointer,
        wheel_gear_caps: if axes & (1 << gultall_core::input::REL_WHEEL) != 0 {
            gear_caps
        } else {
            0
        },
        irq: Lock::new(Irq {
            pending: false,
            waiter: ptr::null_mut(),
        }),
        worker: AtomicPtr::new(ptr::null_mut()),
        device: Some(device),
        registration: None,
        #[cfg(feature = "qualification")]
        paused: core::sync::atomic::AtomicBool::new(false),
        #[cfg(feature = "qualification")]
        failed: core::sync::atomic::AtomicBool::new(false),
        used_index: UnsafeCell::new(0),
        available_index: UnsafeCell::new(capacity),
    })?;
    // SAFETY: private zeroed DMA frames; descriptor/event ranges fit their pages.
    unsafe {
        let d = hw.descriptors.ptr::<u64>();
        let a = hw.available.ptr::<u16>();
        for i in 0..capacity as usize {
            d.add(i * 2)
                .write(hw.events.physical().value() + i as u64 * 8);
            d.add(i * 2 + 1).write(8 | (2u64 << 32)); // len=8, device writable, no chains.
            a.add(2 + i).write(i as u16);
        }
        a.add(1).write(capacity);
    }
    // Mask every table entry before enabling MSI-X; queue/config use entry zero.
    for i in 0..msix.len / 16 {
        msix.w32(i * 16 + 12, 1);
    }
    let mut pending = PENDING.lock();
    hw.next = pending.take();
    *pending = Some(hw);
    crate::klog::public!("INPUT discovered PCI={:06x} eventq={}", f.0, capacity);
    Ok(())
}
/// Return whether an Escape-capable keyboard was brought online.
pub fn activate() -> bool {
    let mut list = PENDING.lock().take();
    let mut ordered = None;
    while let Some(mut node) = list {
        list = node.next.take();
        node.next = ordered;
        ordered = Some(node);
    }
    list = ordered;
    let mut numbers = [0u64; 2];
    let mut keyboard = false;
    while let Some(mut hw) = list {
        list = hw.next.take();
        let result = (|| {
            let ctx = filesystem::context()?;
            let parent = ctx
                .namespace
                .resolve(&AccessContext::Kernel, &ctx.snapshot(), b"/dev")
                .map_err(|_| Error::Invalid)?;
            let mut name = [0u8; 28];
            name[..8].copy_from_slice(if hw.pointer { b"relmouse" } else { b"keyboard" });
            let number = &mut numbers[usize::from(hw.pointer)];
            let mut digits = [0u8; 20];
            let mut n = *number;
            let mut count = 0;
            loop {
                digits[count] = b'0' + (n % 10) as u8;
                count += 1;
                n /= 10;
                if n == 0 {
                    break;
                }
            }
            for i in 0..count {
                name[8 + i] = digits[count - 1 - i];
            }
            let next_number = number.checked_add(1).ok_or(Error::Exhausted)?;
            let c = hw.common;
            c.w16(22, 0);
            c.w16(24, hw.capacity);
            c.w16(26, 0);
            c.w16(16, 0);
            if c.r16(26) != 0 || c.r16(16) != 0 {
                return Err(Error::Unsupported);
            }
            let vector = crate::virtio_pci::Vector::reserve()?;
            let worker = task::construct_worker(worker_entry as *const () as u64)?;
            #[cfg(feature = "graphics-tests")]
            let registration =
                crate::graphics_tests::input_registration_failure(hw.function, hw.pointer, *number);
            #[cfg(not(feature = "graphics-tests"))]
            let registration = Ok(());
            let registration = registration.and_then(|()| {
                ctx.namespace
                    .register(
                        &parent,
                        &name[..8 + count],
                        hw.device.as_ref().unwrap().clone(),
                    )
                    .map_err(|e| {
                        if e == crate::vfs::FsError::NoMemory {
                            Error::Exhausted
                        } else {
                            Error::Invalid
                        }
                    })
            });
            if let Err(error) = registration {
                // SAFETY: no publication or IRQ can access this private worker.
                unsafe {
                    task::discard(worker);
                }
                return Err(error);
            }
            *number = next_number;
            hw.registration = Some(Registration {
                namespace: ctx.namespace,
                parent: parent.clone(),
                name,
                len: 8 + count,
            });
            hw.worker.store(worker, Ordering::Relaxed);
            let vector = vector.publish();
            crate::virtio_pci::enable_split_queue(c, &hw.descriptors, &hw.available, &hw.used);
            let apic = arch::by_index(0).apic;
            hw.msix.w32(0, 0xfee00000 | (apic << 12));
            hw.msix.w32(4, 0);
            hw.msix.w32(8, vector as u32);
            hw.function.write_word(
                hw.msix_cap + 2,
                (hw.function.word(hw.msix_cap + 2) | 0x8000) & !0x4000,
            );
            hw.function.write_word(4, hw.function.word(4) | 0x406); // memory, bus master, INTx disabled
            let pointer = &*hw as *const Hardware as *mut Hardware;
            ROUTES[vector].store(pointer, Ordering::Release);
            fence(Ordering::SeqCst);
            c.w8(20, 1 | 2 | 8 | 4);
            crate::system_reports::platform::msix(vector, apic, hw.function.0, "virtio-input");
            crate::virtio_pci::queue_interrupt_mask(hw.msix, vector, false);
            hw.notify.w16(hw.notify_offset, 0);
            // SAFETY: fully funded permanent worker; pointer/route lifetime lasts
            // until reboot. DMA is enabled only after the ownership publication.
            unsafe {
                task::publish_worker(worker);
            }
            let source = hw.device.as_ref().unwrap().input.as_ref().unwrap();
            source.register_keyboard();
            crate::klog::public!(
                "INPUT registered /dev/{} source={} observed-state-only=1",
                core::str::from_utf8(&name[..8 + count]).unwrap(),
                source.id
            );
            Ok(())
        })();
        if let Err(e) = result {
            crate::klog::public!("INPUT activation failed: {:?}", e);
        } else {
            // Probe classifies a device as a keyboard only if it has Escape.
            keyboard |= !hw.pointer;
            core::mem::forget(hw);
        } // hardware/route permanent boot owner
    }
    keyboard
}
pub fn interrupt(vector: usize) -> bool {
    let p = ROUTES[vector].load(Ordering::Acquire);
    if p.is_null() {
        return false;
    }
    // SAFETY: route owns this immutable Hardware until reboot. IRQ-only fields
    // use the lock; worker cannot free or repurpose the route during this boot.
    let hw = unsafe { &*p };
    let mut wakes = WakeBatch::new();
    let mut irq = hw.irq.lock();
    crate::virtio_pci::queue_interrupt_mask(hw.msix, vector, true);
    irq.pending = true;
    if !irq.waiter.is_null() {
        wakes.wake(irq.waiter);
    }
    drop(irq);
    wakes.publish();
    true
}
extern "C" fn worker_entry() -> ! {
    let me = task::current();
    let (vector, p) = ROUTES
        .iter()
        .map(|r| r.load(Ordering::Acquire))
        .enumerate()
        .find(|(_, p)| {
            !p.is_null()
        // SAFETY: every published route pins Hardware permanently.
        && unsafe{(**p).worker.load(Ordering::Relaxed)==me}
        })
        .expect("worker route");
    // SAFETY: worker is sole ring consumer; route pins hardware for its lifetime.
    let hw = unsafe { &*p };
    let mut report = [(0u16, 0u16, 0i32); BUDGET];
    let mut count = 0;
    let mut boundary = None;
    loop {
        #[cfg(feature = "qualification")]
        if PAUSE.load(Ordering::Acquire) {
            hw.paused.store(true, Ordering::Release);
            while PAUSE.load(Ordering::Acquire) {
                core::hint::spin_loop();
            }
            hw.paused.store(false, Ordering::Release);
        }
        let result = hw.drain(&mut report, &mut count, &mut boundary);
        if let Err(e) = result {
            crate::virtio_pci::queue_interrupt_mask(hw.msix, vector, true);
            hw.common.w8(20, 0);
            let mut reset = false;
            for _ in 0..100_000 {
                if hw.common.r8(20) == 0 {
                    reset = true;
                    break;
                }
            }
            // Retain DMA even after reset in this initial permanent-source owner;
            // failed quiescence cannot expose recycled frames to hardware.
            if let Some(reg) = &hw.registration {
                let _ = reg.namespace.unregister(&reg.parent, &reg.name[..reg.len]);
            }
            hw.device.as_ref().unwrap().disconnect();
            crate::log!(
                "INPUT failed source={} reason={:?} quiesced={} DMA-retained=1\n",
                hw.device.as_ref().unwrap().input.as_ref().unwrap().id,
                e,
                reset
            );
            loop {
                let flags = arch::disable();
                let mut irq = hw.irq.lock();
                task::prepare_park(me);
                irq.waiter = me;
                drop(irq);
                task::park(flags);
            }
        }
        let flags = arch::disable();
        let mut irq = hw.irq.lock();
        if irq.pending {
            irq.pending = false;
            drop(irq);
            arch::restore(flags);
            continue;
        }
        task::prepare_park(me);
        irq.waiter = me;
        // Unmask before final used-index check. A racing MSI sets pending or
        // wakes Parking; neither completion nor interrupt can be lost.
        crate::virtio_pci::queue_interrupt_mask(hw.msix, vector, false);
        fence(Ordering::SeqCst);
        // SAFETY: only this worker owns used_index; used header is device-written.
        let ready = unsafe { hw.used.ptr::<u16>().add(1).read_volatile() != *hw.used_index.get() };
        if ready {
            let mut wakes = WakeBatch::new();
            wakes.wake(me);
            drop(irq);
            wakes.publish();
        } else {
            drop(irq);
        }
        task::park(flags);
        hw.irq.lock().waiter = ptr::null_mut();
    }
}
impl Hardware {
    fn drain(
        &self,
        report: &mut [(u16, u16, i32); BUDGET],
        count: &mut usize,
        boundary: &mut Option<crate::seat::ReportBoundary>,
    ) -> Result<(), Error> {
        #[cfg(feature = "qualification")]
        if self.failed.load(Ordering::Acquire) {
            return Err(Error::Invalid);
        }
        if self.common.r8(20) & 0xcf != 0x0f || self.common.r8(21) != self.config_generation {
            return Err(Error::Invalid);
        }
        // SAFETY: only this worker modifies indices; DMA slots are read after
        // acquiring used.idx and returned only after copying their event bytes.
        unsafe {
            let last = &mut *self.used_index.get();
            let avail = &mut *self.available_index.get();
            let end = self.used.ptr::<u16>().add(1).read_volatile();
            fence(Ordering::Acquire);
            let n = end.wrapping_sub(*last);
            if n > self.capacity {
                return Err(Error::Invalid);
            }
            let mut seen = [false; BUDGET];
            for _ in 0..n {
                let slot = usize::from(*last % self.capacity);
                let used = self.used.ptr::<u32>().add(1 + slot * 2);
                let id = used.read_volatile() as usize;
                let length = used.add(1).read_volatile();
                if id >= self.capacity as usize || seen[id] || length != 8 {
                    return Err(Error::Invalid);
                }
                seen[id] = true;
                let event = self.events.ptr::<u16>().add(id * 4);
                let kind = event.read_volatile();
                let code = event.add(1).read_volatile();
                let value = event.add(2).cast::<i32>().read_volatile();
                if *count == BUDGET {
                    return Err(Error::Unsupported);
                }
                let source = self.device.as_ref().unwrap().input.as_ref().unwrap();
                if *count == 0 {
                    *boundary = source.report_boundary();
                }
                report[*count] = (kind, code, value);
                *count += 1;
                #[cfg(feature = "graphics-tests")]
                if self.pointer
                    && *count == 2
                    && report[0].0 == input::REL
                    && report[0].1 == 0
                    && report[1] == (1, 0x110, 1)
                {
                    crate::graphics_tests::pause(crate::graphics_tests::POINTER);
                }
                if kind == 0 && code == 0 {
                    if self.pointer {
                        // Count every transport record toward BUDGET. Filter
                        // compatibility releases before publishing the report,
                        // since the native ABI represents wheels as relative axes.
                        let mut retained = 0;
                        for i in 0..*count {
                            let event = report[i];
                            if !gultall_core::input::virtio_wheel_release(
                                self.wheel_gear_caps,
                                event,
                            ) {
                                report[retained] = event;
                                retained += 1;
                            }
                        }
                        source.report_at(&report[..retained], boundary.take())?;
                    } else {
                        source.report(&report[..*count])?;
                    }
                    *count = 0;
                } else if kind != 1 && !(self.pointer && kind == input::REL) {
                    return Err(Error::Unsupported);
                }
                *last = last.wrapping_add(1);
                self.available
                    .ptr::<u16>()
                    .add(2 + usize::from(*avail % self.capacity))
                    .write_volatile(id as u16);
                *avail = avail.wrapping_add(1);
            }
            fence(Ordering::Release);
            self.available.ptr::<u16>().add(1).write_volatile(*avail);
            fence(Ordering::SeqCst);
            if n != 0 {
                self.notify.w16(self.notify_offset, 0);
            }
        }
        Ok(())
    }
}

#[cfg(feature = "qualification")]
static PAUSE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
#[cfg(feature = "qualification")]
pub fn pause(value: bool) -> u64 {
    if value {
        PAUSE.store(true, Ordering::Release);
        let flags = arch::disable();
        for vector in 66..255 {
            interrupt(vector);
        }
        arch::restore(flags);
        for route in &ROUTES {
            let p = route.load(Ordering::Acquire);
            if p.is_null() {
                continue;
            }
            // SAFETY: route pins hardware; worker publishes its pause handshake.
            let hw = unsafe { &*p };
            while !hw.paused.load(Ordering::Acquire) {
                core::hint::spin_loop();
            }
        }
        0
    } else {
        let mut full = 0;
        for route in &ROUTES {
            let p = route.load(Ordering::Acquire);
            if p.is_null() {
                continue;
            }
            // SAFETY: all workers acknowledged pause and cannot modify indices.
            let hw = unsafe { &*p };
            // SAFETY: paused consumer index is stable; used.idx is device-written.
            let n = unsafe {
                hw.used
                    .ptr::<u16>()
                    .add(1)
                    .read_volatile()
                    .wrapping_sub(*hw.used_index.get())
            };
            if n == hw.capacity {
                full += 1;
            }
        }
        assert!(full > 0, "transport eventq was not exhausted");
        PAUSE.store(false, Ordering::Release);
        full
    }
}

/// Controlled transport failure exercises the ordinary worker teardown. It
/// changes no input event, buffer contents, source snapshot or user output.
#[cfg(feature = "qualification")]
pub fn test_failure(source: u64) {
    for (vector, route) in ROUTES.iter().enumerate() {
        let p = route.load(Ordering::Acquire);
        if p.is_null() {
            continue;
        }
        // SAFETY: route is permanently owned, including after disconnection.
        let hw = unsafe { &*p };
        let input = hw.device.as_ref().unwrap().input.as_ref().unwrap();
        if input.id != source {
            continue;
        }
        hw.failed.store(true, Ordering::Release);
        let flags = arch::disable();
        interrupt(vector);
        arch::restore(flags);
        while input.connected() {
            core::hint::spin_loop();
        }
        return;
    }
    panic!("unknown failure source");
}

/// Qualification observes real committed reports to establish the before-open
/// barrier. This neither supplies events nor changes the observed snapshot.
#[cfg(feature = "qualification")]
pub fn test_sequence(source: u64) -> u64 {
    for route in &ROUTES {
        let p = route.load(Ordering::Acquire);
        if !p.is_null() {
            // SAFETY: route pins the hardware/source permanently.
            let hw = unsafe { &*p };
            let input = hw.device.as_ref().unwrap().input.as_ref().unwrap();
            if input.id == source {
                return input.observed_sequence();
            }
        }
    }
    panic!("missing qualification source");
}

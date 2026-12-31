//! One ACPI-declared i8042 controller. The BSP owns boot commands while both
//! routes are masked. After publication, both IRQs use the same status/data
//! reader under CAPTURE and dispatch to separate port FIFOs and workers.
use crate::{
    arch, input, ioapic,
    process::TaskDeadline,
    sync::Lock,
    task::{self, Task, WakeBatch},
    virtio_pci::Vector,
};
use core::{
    ptr,
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
};
use gultall_core::{
    Error,
    ps2::{CaptureFailure, Decoder, KeyboardRecovery, PointerPacket},
};
static PRESENT: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static CONTROL: AtomicU8 = AtomicU8::new(0);
static AUX_VECTOR: AtomicU8 = AtomicU8::new(0);
static AUX_DIAGNOSTICS: AtomicBool = AtomicBool::new(false);
static POLL_TIMER: Lock<Option<TaskDeadline>> = Lock::new(None);
static POLLED_PORTS: AtomicU8 = AtomicU8::new(0);
#[cfg(feature = "m32a-keyboard-tests")]
static INJECT_LOSS: AtomicBool = AtomicBool::new(true);
#[cfg(feature = "m32a-keyboard-tests")]
static CORRUPT_ECHO: AtomicBool = AtomicBool::new(false);
const KEYBOARD_NAME: &[u8] = b"keyboard-i8042";
const AUX_NAME: &[u8] = b"relmouse-trackpoint";
const TRANSLATION: u8 = 0x40;
const POLL_INTERVAL_NS: u64 = 8_000_000;
struct Capture {
    queue: gultall_core::ps2::Capture,
    worker: *mut Task,
    aux: gultall_core::ps2::Capture,
    aux_worker: *mut Task,
    leds: gultall_core::ps2_leds::Leds,
}
// SAFETY: permanent task pointer is published under CAPTURE before IRQ unmask.
unsafe impl Send for Capture {}
static CAPTURE: Lock<Capture> = Lock::new(Capture {
    queue: gultall_core::ps2::Capture::new(),
    worker: ptr::null_mut(),
    aux: gultall_core::ps2::Capture::aux(),
    aux_worker: ptr::null_mut(),
    leds: gultall_core::ps2_leds::Leds::new(),
});
static LED_TIMER: AtomicBool = AtomicBool::new(false);
static KEYBOARD_INPUT: Lock<Option<input::Registration>> = Lock::new(None);
static AUX_INPUT: Lock<Option<input::Registration>> = Lock::new(None);
pub fn firmware(fadt: &[u8]) {
    let presence = gultall_core::acpi::keyboard_presence(fadt);
    PRESENT.store(presence.is_some(), Ordering::Relaxed);
    crate::klog::public!("I8042 firmware discovery={:?}", presence);
}

/// Enable i8042 discovery when the ACPI namespace advertises a standard
/// PNP0303/PNP030B keyboard device at ports 0x60/0x64.
pub(crate) fn enable_from_namespace() {
    if !PRESENT.swap(true, Ordering::Relaxed) {
        crate::klog::public!("I8042 firmware discovery=Namespace(PNP0303/PNP030B)");
    }
}
fn wait_write() -> Result<(), Error> {
    for _ in 0..100_000 {
        if arch::inb(0x64) & 2 == 0 {
            return Ok(());
        }
        core::hint::spin_loop();
    }
    Err(Error::Timeout)
}
fn command(byte: u8) -> Result<(), Error> {
    wait_write()?;
    arch::outb(0x64, byte);
    Ok(())
}
fn data(byte: u8) -> Result<(), Error> {
    wait_write()?;
    arch::outb(0x60, byte);
    Ok(())
}
fn reply() -> Result<u8, Error> {
    for _ in 0..1_000_000 {
        let status = arch::inb(0x64);
        if status & 1 != 0 {
            let b = arch::inb(0x60);
            if status & 0x20 != 0 {
                continue;
            }
            if status & 0xc0 != 0 {
                return Err(Error::Invalid);
            }
            return Ok(b);
        }
        core::hint::spin_loop();
    }
    Err(Error::Timeout)
}
fn keyboard(byte: u8) -> Result<(), Error> {
    for _ in 0..3 {
        data(byte)?;
        let mut resend = false;
        // Boot-only command traffic can follow scan bytes buffered by firmware
        // or a key held across port enable. These precede driver capture and do
        // not establish observed state. Bound total polling, not per-byte waits.
        for _ in 0..1_000_000 {
            let status = arch::inb(0x64);
            if status & 1 == 0 {
                core::hint::spin_loop();
                continue;
            }
            let reply = arch::inb(0x60);
            if status & 0x20 != 0 {
                continue;
            }
            if status & 0xc0 != 0 {
                return Err(Error::Invalid);
            }
            match reply {
                0xfa => return Ok(()),
                0xfe => {
                    resend = true;
                    break;
                }
                0 | 0xff | 0xfc | 0xfd => return Err(Error::Invalid),
                _ => {} // stale pre-capture scan byte, never a controller config
            }
        }
        if !resend {
            return Err(Error::Timeout);
        }
    }
    Err(Error::Timeout)
}

// The keyboard has started reporting by the time AUX discovery runs. Preserve
// its bytes while filtering controller-tagged AUX replies. Use real elapsed
// time because an absent device may never answer the selected port.
fn aux_reply(deadline: u64) -> Result<u8, Error> {
    while crate::clock::monotonic_ns()? < deadline {
        let status = arch::inb(0x64);
        if status & 1 != 0 {
            let byte = arch::inb(0x60);
            if status & 0x20 == 0 {
                CAPTURE.lock().queue.push(status, byte);
            } else if status & 0xc0 != 0 {
                return Err(Error::Invalid);
            } else {
                return Ok(byte);
            }
        }
        core::hint::spin_loop();
    }
    Err(Error::Timeout)
}

fn aux_deadline() -> Result<u64, Error> {
    crate::clock::monotonic_ns()?
        .checked_add(200_000_000)
        .ok_or(Error::Timeout)
}

fn aux_command(byte: u8) -> Result<(), Error> {
    let deadline = aux_deadline()?;
    for _ in 0..3 {
        command(0xd4)?;
        data(byte)?;
        match aux_reply(deadline)? {
            0xfa => return Ok(()),
            0xfe => {}
            _ => return Err(Error::Invalid),
        }
    }
    Err(Error::Unsupported)
}

fn identify_aux() -> Result<(u8, u8), Error> {
    aux_command(0xf5)?; // Quiesce streaming before identification.
    match aux_command(0xe1) {
        Ok(()) => {
            let deadline = aux_deadline()?;
            let variant = aux_reply(deadline)?;
            let firmware = aux_reply(deadline)?;
            if variant != 3 {
                return Err(Error::Unsupported);
            }
            Ok((variant, firmware))
        }
        Err(Error::Unsupported | Error::Timeout | Error::Invalid) => {
            aux_command(0xf2)?;
            if aux_reply(aux_deadline()?)? != 0 {
                return Err(Error::Unsupported);
            }
            Ok((0, 0)) // Standard three-byte PS/2 mouse.
        }
        Err(e) => Err(e),
    }
}

fn activate_aux(route: ioapic::Route, control: u8, irq_enabled: bool) -> Result<(), Error> {
    let vector = Vector::reserve()?;
    route.mask_existing();
    command(0xa8)?;
    let result = (|| {
        let (variant, firmware) = identify_aux()?;
        let name = if variant == 0 {
            b"relmouse-ps2"
        } else {
            AUX_NAME
        };
        let mut buttons = [0; input::KEY_BYTES];
        buttons[0x110 / 8] = 7;
        let source = input::Source::pointer(buttons, 3)?;
        let registration = input::Registration::prepare(name, source)?;
        let worker = task::construct_worker(aux_worker_entry as *const () as u64)?;
        if let Err(error) = registration.publish() {
            // SAFETY: the worker is still private.
            unsafe { task::discard(worker) };
            return Err(error);
        }
        let start = (|| {
            command(0x60)?;
            data((control & !0x20) | 2)?;
            aux_command(0xf4)
        })();
        if let Err(e) = start {
            registration.retire();
            // SAFETY: the route is still masked and the worker is private.
            unsafe { task::discard(worker) };
            return Err(e);
        }
        let vector = vector.publish() as u8;
        route.configure(vector, arch::by_index(0).apic, "i8042-aux");
        let id = registration.source.id;
        *AUX_INPUT.lock() = Some(registration);
        CAPTURE.lock().aux_worker = worker;
        // SAFETY: fully initialized permanent worker, reachable through CAPTURE.
        unsafe { task::publish_worker(worker) };
        AUX_VECTOR.store(vector, Ordering::Release);
        route.set_masked(vector, !irq_enabled);
        crate::klog::public!(
            "INPUT registered /dev/{} source={} variant={:02x} firmware={:02x}",
            core::str::from_utf8(name).unwrap(),
            id,
            variant,
            firmware
        );
        Ok(())
    })();
    if result.is_err() {
        let _ = command(0xa7);
        let _ = command(0x60).and_then(|()| data(control));
    }
    result
}
pub fn probe(diagnostics: bool) {
    if !PRESENT.load(Ordering::Relaxed) || !ioapic::available() {
        crate::klog::public!("I8042 unavailable: firmware declaration or IRQ route absent");
        return;
    }
    AUX_DIAGNOSTICS.store(diagnostics, Ordering::Relaxed);
    let result = (|| {
        command(0xad)?;
        command(0xa7)?; // quiesce both ports, no controller self-reset
        for _ in 0..256 {
            if arch::inb(0x64) & 1 == 0 {
                break;
            }
            arch::inb(0x60);
        }
        if arch::inb(0x64) & 1 != 0 {
            return Err(Error::Invalid);
        }
        command(0x20)?;
        let config = reply()?;
        command(0x60)?;
        // Activation enables translation before enabling scanning.
        let control = (config | 0x20 | 8) & !(3 | TRANSLATION);
        CONTROL.store((control | TRANSLATION) & !0x10, Ordering::Relaxed);
        data(control)?; // AUX off, ignore keylock, IRQs off
        command(0xab)?;
        if reply()? != 0 {
            return Err(Error::Unsupported);
        }
        command(0xae)?;
        // F5 restores keyboard defaults and disables scanning. Like Linux
        // atkbd on a translated port, use default set 2. Some ThinkPad boots
        // never acknowledge the parameter of an explicit F0 02 exchange.
        keyboard(0xf5)?;
        // Scanning remains off until source/worker/route publication.
        READY.store(true, Ordering::Release);
        Ok(())
    })();
    if let Err(e) = result {
        let _ = command(0xad);
        crate::klog::public!("I8042 initialization failed: {:?}", e);
    } else {
        crate::klog::public!(
            "I8042 initialized default-set2 translation-deferred=1 keylock-ignored=1 AUX-disabled=1"
        );
    }
}
/// Return whether the keyboard worker and IRQ route were brought online.
pub fn activate() -> bool {
    if !READY.load(Ordering::Acquire) {
        return false;
    }
    let result = (|| {
        let source = input::Source::with_leds(Decoder::capabilities(), Some(set_leds))?;
        let registration = input::Registration::prepare(KEYBOARD_NAME, source)?;
        let worker = task::construct_worker(worker_entry as *const () as u64)?;
        if let Err(error) = registration.publish() {
            // SAFETY: the worker is still private.
            unsafe { task::discard(worker) };
            return Err(error);
        }
        let control = CONTROL.load(Ordering::Relaxed) | 1;
        let start = (|| {
            // Configure while scanning is still disabled. A key arriving after
            // F4 must never be mistaken for a controller configuration reply.
            command(0x60)?;
            data(control)?;
            keyboard(0xf4)?;
            Ok::<(), Error>(())
        })();
        if let Err(e) = start {
            let _ = command(0xad);
            registration.retire();
            // SAFETY: IRQ is still masked; unpublished private worker.
            unsafe {
                task::discard(worker);
            }
            return Err(e);
        }
        let id = registration.source.id;
        *KEYBOARD_INPUT.lock() = Some(registration);
        CAPTURE.lock().worker = worker;
        // SAFETY: permanent source and IRQ pointer retain this fully funded task.
        unsafe {
            task::publish_worker(worker);
        }
        let test_poll = cfg!(feature = "trackpoint-tests") && crate::boot::flag(b"i8042-poll-test");
        if let Some(route) = ioapic::aux()
            && let Err(e) = activate_aux(route, control, !test_poll)
        {
            crate::klog::public!("I8042 TrackPoint probe omitted: {:?}", e);
        }
        let polling = if test_poll || needs_polling() {
            match start_polling() {
                Ok(()) => true,
                Err(error) => {
                    crate::klog::public!("I8042 polling fallback unavailable: {error:?}");
                    false
                }
            }
        } else {
            false
        };
        ioapic::enable(arch::by_index(0).apic, !test_poll || !polling);
        // Prime capture for bytes arriving between F4 ACK and route unmask,
        // including controllers that do not replay an edge masked by IOAPIC.
        interrupt();
        crate::klog::public!(
            "INPUT registered /dev/keyboard-i8042 source={} observed-state-only=1",
            id
        );
        Ok(())
    })();
    if let Err(e) = result {
        crate::klog::public!("I8042 activation failed: {:?}", e);
        return false;
    }
    true
}

fn needs_polling() -> bool {
    let identity = crate::smbios::identity();
    identity
        .manufacturer
        .is_some_and(|name| name.bytes() == b"LENOVO")
        && identity
            .product_name
            .is_some_and(|name| name.bytes() == b"21RX000JUS")
}

fn start_polling() -> Result<(), Error> {
    let timer = TaskDeadline::new()?;
    let worker = task::construct_worker(poll_worker_entry as *const () as u64)?;
    *POLL_TIMER.lock() = Some(timer);
    // SAFETY: the worker and its private deadline are fully funded. Both
    // device command exchanges have finished before it can read the latch.
    unsafe { task::publish_worker(worker) };
    crate::klog::public!("I8042 periodic capture enabled for keyboard and AUX");
    Ok(())
}

extern "C" fn poll_worker_entry() -> ! {
    let timer = POLL_TIMER.lock().take().expect("i8042 poll deadline");
    while capture_output(true) {
        timer.park_until(crate::process::now().saturating_add(POLL_INTERVAL_NS));
    }
    drop(timer);
    task::finish_worker()
}

/// IRQ drains at most one funded interval. Status and data must be read under
/// one lock, since either IRQ can encounter bytes from both ports.
pub fn interrupt() -> bool {
    capture_output(false)
}

fn capture_output(polled: bool) -> bool {
    let mut q = CAPTURE.lock();
    let aux_routed = AUX_VECTOR.load(Ordering::Relaxed) != 0;
    if q.worker.is_null() && (!aux_routed || polled && q.aux_worker.is_null()) {
        return false;
    }
    let mut ports = 0;
    for _ in 0..64 {
        let status = arch::inb(0x64);
        if status & 1 == 0 {
            break;
        }
        let byte = arch::inb(0x60);
        if status & 0x20 == 0 && !q.worker.is_null() {
            #[cfg(feature = "m32a-keyboard-tests")]
            if byte == 0x58 && INJECT_LOSS.swap(false, Ordering::AcqRel) {
                q.queue.fail(CaptureFailure::FifoFull);
            }
            // Test images substitute error markers for F10 and F11 make codes.
            #[cfg(feature = "m32a-keyboard-tests")]
            let byte = match byte {
                // F9 also corrupts the first echo reply during recovery.
                0x43 => {
                    CORRUPT_ECHO.store(true, Ordering::Relaxed);
                    0
                }
                0xee if CORRUPT_ECHO.swap(false, Ordering::Relaxed) => 0xff,
                0x44 => 0,
                0x57 => 0xff,
                other => other,
            };
            q.queue.push(status, byte);
            ports |= 1;
        } else if status & 0x20 != 0 && !q.aux_worker.is_null() {
            q.aux.push(status, byte);
            ports |= 2;
        }
    }
    let mut wakes = WakeBatch::new();
    if !q.worker.is_null() && q.queue.pending() {
        wakes.wake(q.worker);
    }
    if !q.aux_worker.is_null() && q.aux.pending() {
        wakes.wake(q.aux_worker);
    }
    drop(q);
    wakes.publish();
    if polled && ports != 0 {
        let first = ports & !POLLED_PORTS.fetch_or(ports, Ordering::Relaxed);
        for (bit, port) in [(1, "keyboard"), (2, "AUX")] {
            if first & bit != 0 {
                crate::klog::public!("I8042 periodic capture recovered {port} output");
            }
        }
    }
    true
}

pub fn aux_interrupt(vector: u64) -> bool {
    vector == u64::from(AUX_VECTOR.load(Ordering::Acquire)) && interrupt()
}

extern "C" fn aux_worker_entry() -> ! {
    let registration = AUX_INPUT.lock().take().unwrap();
    let source = &registration.source;
    let source_id = source.id;
    let mut buttons = 0u8;
    let mut bytes = [0; 3];
    let mut at = 0;
    let mut boundary = None;
    let mut first_packet = AUX_DIAGNOSTICS.load(Ordering::Relaxed);
    let mut first_buttons = if first_packet { 7 } else { 0 };
    loop {
        let flags = arch::disable();
        let mut capture = CAPTURE.lock();
        let worker = capture.aux_worker;
        if let Some(reason) = capture.aux.failure() {
            capture.aux_worker = ptr::null_mut();
            // Inhibit the failed port if the command latch is free. Leave IRQ12
            // routed so pending bytes, or a still-streaming device, get drained.
            if arch::inb(0x64) & 2 == 0 {
                arch::outb(0x64, 0xa7);
            }
            drop(capture);
            arch::restore(flags);
            registration.retire();
            drop(registration);
            crate::klog::public!(
                "I8042 TrackPoint disconnected: source={} reason={:?}",
                source_id,
                reason
            );
            loop {
                let flags = arch::disable();
                task::prepare_park(worker);
                task::park(flags);
            }
        }
        let Some(byte) = capture.aux.pop() else {
            task::prepare_park(worker);
            drop(capture);
            task::park(flags);
            continue;
        };
        drop(capture);
        arch::restore(flags);
        if at == 0 {
            boundary = source.report_boundary();
        }
        bytes[at] = byte;
        at += 1;
        if at != bytes.len() {
            continue;
        }
        at = 0;
        let Some(packet) = PointerPacket::decode(bytes) else {
            CAPTURE.lock().aux.fail(CaptureFailure::PointerFraming);
            continue;
        };
        if first_packet {
            first_packet = false;
            crate::log!("I8042 TrackPoint first packet received\n");
        }
        let new_buttons = packet.buttons & first_buttons;
        for (bit, name) in [(1, "left"), (2, "right"), (4, "middle")] {
            if new_buttons & bit != 0 {
                crate::log!("I8042 TrackPoint first {} press received\n", name);
            }
        }
        first_buttons &= !new_buttons;
        let mut report = [(0, 0, 0); 6];
        let mut count = 0;
        for (axis, delta) in [(0, packet.x), (1, packet.y)] {
            if delta != 0 {
                report[count] = (input::REL, axis, delta);
                count += 1;
            }
        }
        for bit in 0..3 {
            let mask = 1 << bit;
            if (buttons ^ packet.buttons) & mask != 0 {
                report[count] = (1, 0x110 + bit, i32::from(packet.buttons & mask != 0));
                count += 1;
            }
        }
        buttons = packet.buttons;
        if count != 0
            && let Err(error) = source.report_at(&report[..=count], boundary)
        {
            CAPTURE.lock().aux.fail(CaptureFailure::SourceReport(error));
        }
    }
}
// Requesters retain no task/caller pointer. CAPTURE linearizes latest desired
// state and wake/park registration. Only the worker writes runtime commands.
fn set_leds(mask: u8) -> Result<(), i64> {
    let mut q = CAPTURE.lock();
    if q.worker.is_null() {
        return Err(-19);
    }
    if !q.leds.request(mask) {
        return Err(-5);
    }
    // A seat resync may change the desired mask during backoff. Keep the
    // latest request for the worker without starting a command in a lost epoch.
    if q.queue.failure().is_some() {
        return Ok(());
    }
    LED_TIMER.store(q.leds.busy(), Ordering::Release);
    let mut wakes = WakeBatch::new();
    wakes.wake(q.worker);
    drop(q);
    wakes.publish();
    Ok(())
}
/// Finish previously admitted LED traffic before a foreground replacement can
/// submit its policy. The permanent worker owns controller I/O and deadlines.
/// Never call under a source/seat/condition lock or with interrupts disabled.
pub fn drain_leds() -> Result<(), i64> {
    let deadline = crate::process::now()
        .checked_add(4_000_000_000)
        .ok_or(-75)?;
    loop {
        let capture = CAPTURE.lock();
        if !capture.leds.busy() {
            return Ok(());
        }
        drop(capture);
        if crate::process::now() >= deadline {
            return Err(-5);
        }
        // SAFETY: no short locks or borrowed task state; preserve this kernel
        // continuation while allowing the permanent driver worker to execute.
        unsafe {
            core::arch::asm!("int 0x41");
        }
    }
}
#[cfg(feature = "console-tests")]
pub(crate) fn test_applied_leds() -> Result<u64, i64> {
    drain_leds()?;
    CAPTURE.lock().leds.applied().map(u64::from).ok_or(-19)
}
#[cfg(feature = "console-tests")]
pub(crate) fn test_pending_leds() -> bool {
    CAPTURE.lock().leds.busy()
}
/// The BSP clockevent preserves the LED protocol retry cadence while busy.
pub(crate) fn timer_pending() -> bool {
    LED_TIMER.load(Ordering::Acquire)
}

/// APIC timer interrupts only wake the permanent worker while commands need
/// service. No polling/data-port reads or deadline scans run in IRQ context.
pub fn tick() {
    if !timer_pending() {
        return;
    }
    let q = CAPTURE.lock();
    let mut wakes = WakeBatch::new();
    if !q.worker.is_null() && q.queue.failure().is_none() && q.leds.busy() {
        wakes.wake(q.worker);
    }
    drop(q);
    wakes.publish();
}

/// Only the keyboard worker issues runtime keyboard commands. IRQ capture
/// stays active on both ports during recovery. Polling also drains a latched
/// byte if the controller dropped an edge. No polling holds CAPTURE across
/// a wait or consumes an AUX reply as a keyboard response.
fn probe_keyboard(source: u64, timer: &TaskDeadline) -> Result<(), Error> {
    use crate::process::now;
    let exchange = |command, expected| {
        let mut sent = false;
        let mut writes = 0u32;
        let deadline = now().saturating_add(200_000_000);
        while now() < deadline {
            interrupt();
            {
                let mut capture = CAPTURE.lock();
                if let Some(reason) = capture.queue.failure() {
                    drop(capture);
                    crate::klog::public!(
                        "I8042 keyboard recovery capture failed: source={source} command={command:#04x} reason={reason:?}"
                    );
                    return Err(Error::Invalid);
                }
                while let Some(byte) = capture.queue.pop() {
                    if sent && byte == expected {
                        return Ok(());
                    }
                    if sent && byte == 0xfe {
                        sent = false;
                    }
                }
                // Discard queued bytes before sending. A reply already
                // captured or pending in the output latch predates this write.
                if !sent && arch::inb(0x64) & 3 == 0 {
                    arch::outb(0x60, command);
                    sent = true;
                    writes += 1;
                    drop(capture);
                    #[cfg(feature = "m32a-keyboard-tests")]
                    crate::log!("I8042 keyboard recovery wrote {command:#04x}\n");
                }
            }
            timer.park_until(now().saturating_add(1_000_000).min(deadline));
        }
        crate::klog::public!(
            "I8042 keyboard recovery exchange timed out: source={source} command={command:#04x} expected={expected:#04x} writes={writes} waiting_for={}",
            if sent {
                "keyboard reply"
            } else {
                "controller write"
            }
        );
        Err(Error::Timeout)
    };

    // Echo distinguishes a live command channel from an old LED ACK. The
    // first probe can be consumed as the outstanding LED mask. Capture loss
    // invalidates host input state while preserving the scan set and controller
    // translation established at boot. Re-enable scanning and accept new
    // scan bytes only after its ACK.
    match exchange(0xee, 0xee) {
        Err(Error::Timeout) => exchange(0xee, 0xee)?,
        result => result?,
    }
    exchange(0xf4, 0xfa)
}

// One source loss covers the entire gap. Never feed bytes captured during
// backoff to the decoder. AUX remains live throughout, including timed parks.
fn recover_keyboard(
    source: u64,
    recovery: &mut KeyboardRecovery,
    reason: CaptureFailure,
    leds_busy: bool,
) -> Result<(), Error> {
    use crate::process::now;
    let timer = TaskDeadline::new()?;
    let mut timeouts = 0;
    let mut attempt = 0u32;
    loop {
        let start = now();
        let (elapsed, delay) = recovery.next_probe(start);
        attempt = attempt.saturating_add(1);
        if attempt == 1 {
            crate::klog::public!(
                "I8042 keyboard loss: source={source} reason={reason:?} leds_busy_at_loss={leds_busy} since_recovery_ns={elapsed:?} delay_ms={}",
                delay / 1_000_000
            );
        } else {
            crate::klog::public!(
                "I8042 keyboard retry: source={source} attempt={attempt} timeouts={timeouts} delay_ms={}",
                delay / 1_000_000
            );
        }
        let deadline = start.saturating_add(delay);
        while now() < deadline {
            timer.park_until(deadline);
        }
        CAPTURE.lock().queue.restart();
        match probe_keyboard(source, &timer) {
            Ok(()) => {
                recovery.recovered(now());
                return Ok(());
            }
            // Capture failed again during echo or enable-scanning.
            Err(Error::Invalid) => continue,
            Err(Error::Timeout) => {
                timeouts += 1;
                if timeouts == 3 {
                    return Err(Error::Timeout);
                }
            }
            Err(error) => return Err(error),
        }
    }
}

extern "C" fn worker_entry() -> ! {
    let registration = KEYBOARD_INPUT.lock().take().unwrap();
    let source = &registration.source;
    let source_id = source.id;
    let mut decoder = Decoder::new();
    let mut keys = [0u8; input::KEY_BYTES];
    let mut diagnosed = false;
    let mut recovery = KeyboardRecovery::default();
    loop {
        #[cfg(feature = "console-tests")]
        crate::console_tests::led_window();
        let now = crate::process::now();
        let flags = arch::disable();
        let mut q = CAPTURE.lock();
        if let Some(reason) = q.queue.failure() {
            let recoverable = matches!(
                reason,
                CaptureFailure::FifoFull
                    | CaptureFailure::ControllerStatus { .. }
                    | CaptureFailure::KeyboardError { .. }
            );
            if recoverable {
                let leds_busy = q.leds.busy();
                q.leds.restart();
                LED_TIMER.store(false, Ordering::Release);
                drop(q);
                arch::restore(flags);
                let result = source
                    .capture_loss()
                    .and_then(|()| recover_keyboard(source_id, &mut recovery, reason, leds_busy));
                match result {
                    Ok(()) => {
                        decoder = Decoder::new();
                        keys.fill(0);
                        diagnosed = false;
                        crate::klog::public!(
                            "I8042 keyboard resynchronized: source={} reason={:?}",
                            source_id,
                            reason
                        );
                        continue;
                    }
                    Err(error) => {
                        crate::klog::public!(
                            "I8042 keyboard recovery failed: source={} reason={:?} error={:?}",
                            source_id,
                            reason,
                            error
                        );
                        q = CAPTURE.lock();
                    }
                }
            }
            let worker = q.worker;
            // Pending commands cannot finish once this port is retired.
            q.leds = gultall_core::ps2_leds::Leds::new();
            LED_TIMER.store(false, Ordering::Release);
            q.worker = ptr::null_mut();
            if AUX_VECTOR.load(Ordering::Relaxed) != 0 {
                // Keep the route draining so a pending keyboard byte cannot
                // block AUX at the shared controller output latch.
                if arch::inb(0x64) & 2 == 0 {
                    arch::outb(0x64, 0xad);
                }
            } else {
                ioapic::mask();
            }
            drop(q);
            if !recoverable {
                arch::restore(flags);
            }
            registration.retire();
            drop(registration);
            crate::klog::public!(
                "I8042 keyboard disconnected: source={} reason={:?}",
                source_id,
                reason
            );
            loop {
                let flags = arch::disable();
                task::prepare_park(worker);
                task::park(flags);
            }
        }
        let Some(b) = q.queue.pop() else {
            if let Some(byte) = q.leds.poll(now, arch::inb(0x64) & 2 == 0) {
                // Phase is WAIT before outb; IRQ cannot capture an early ACK
                // until CAPTURE releases. Do not spin on input-buffer busy.
                arch::outb(0x60, byte);
            }
            LED_TIMER.store(q.leds.busy(), Ordering::Release);
            if !diagnosed && let Some(reason) = q.leds.failure() {
                diagnosed = true;
                drop(q);
                arch::restore(flags);
                crate::log!(
                    "I8042 LED commands disabled until reboot: {:?}; input preserved\n",
                    reason
                );
                continue;
            }
            task::prepare_park(q.worker);
            drop(q);
            task::park(flags);
            continue;
        };
        #[cfg(feature = "input-led-tests")]
        let before = q.leds.applied();
        let consumed = q.leds.reply(b, now);
        #[cfg(feature = "input-led-tests")]
        let completed = q.leds.applied().filter(|m| Some(*m) != before);
        drop(q);
        arch::restore(flags);
        #[cfg(feature = "input-led-tests")]
        if let Some(mask) = completed {
            crate::serial::print(format_args!("I8042 LED ACK mask={}\n", mask));
        }
        if consumed {
            continue;
        }
        if let Some((key, down)) = decoder.feed(b) {
            let slot = &mut keys[key as usize / 8];
            let bit = 1 << (key % 8);
            let repeat = *slot & bit != 0;
            if down {
                *slot |= bit;
            } else {
                *slot &= !bit;
            }
            let mut report = [
                (1, key, if down { if repeat { 2 } else { 1 } } else { 0 }),
                (0, 0, 0),
                (0, 0, 0),
            ];
            let count = if key == 119 {
                // Pause has no wire release.
                *slot &= !bit;
                report[1] = (1, key, 0);
                3
            } else {
                2
            };
            if let Err(error) = source.report(&report[..count]) {
                CAPTURE
                    .lock()
                    .queue
                    .fail(CaptureFailure::SourceReport(error));
            }
        }
    }
}

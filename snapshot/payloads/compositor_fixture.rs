//! Opt-in M17 delays/failures. All drawing, capability operations, queue
//! traffic and recoveries still run through the regular compositor.
use super::*;
use core::sync::atomic::AtomicBool;
#[path = "desktop_test_barrier.rs"]
mod barrier;

static MODE: AtomicU64 = AtomicU64::new(0);
static DEVICE: AtomicU64 = AtomicU64::new(0);
static USED: AtomicBool = AtomicBool::new(false);
static MEASURED: AtomicBool = AtomicBool::new(false);
static PIN_TARGET: AtomicUsize = AtomicUsize::new(0);

pub fn configure(startup: &p::Startup) {
    if startup.argc < 2 {
        return;
    }
    // SAFETY: native startup owns the kernel-provided argv and terminators.
    let argv = unsafe {
        core::slice::from_raw_parts(startup.argv as *const *const i8, startup.argc as usize)
    };
    // SAFETY: argv contains initialized NUL-terminated input strings.
    let argument = unsafe { core::ffi::CStr::from_ptr(argv[1]) };
    let mode = match argument.to_bytes() {
        b"pre-publish" => 1,
        b"unresponsive" => 2,
        b"publish-exit" => 3,
        b"pause-connect" => 4,
        b"admit-fail" => 5,
        b"refresh" => 6,
        b"timeout" => 7,
        b"image-fail" => 8,
        b"pinned-image" => 9,
        b"budget" => 10,
        b"inherited-lease" => 11,
        _ => 0,
    };
    if let Some(address) = argv.get(2) {
        // SAFETY: this is the third kernel-provided NUL-terminated argument.
        let address = unsafe { core::ffi::CStr::from_ptr(*address) };
        DEVICE.store(
            address.to_str().unwrap().parse().unwrap(),
            Ordering::Release,
        );
    }
    MODE.store(mode, Ordering::Release);
}

fn first(mode: u64) -> bool {
    MODE.load(Ordering::Acquire) == mode && !USED.swap(true, Ordering::AcqRel)
}

pub fn before_publish() -> Result<()> {
    match MODE.load(Ordering::Acquire) {
        1 => Err(-12),
        2 => {
            log(b"M17 diagnostic child before readiness\n");
            sleep(7_000_000_000)?;
            Err(-110)
        }
        _ => Ok(()),
    }
}

pub fn after_publish() {
    if MODE.load(Ordering::Acquire) == 3 {
        log(b"M17 diagnostic exit after publication\n");
        p::exit_status(0);
    }
}

pub fn before_connect_reply() {
    if first(4) {
        log(b"M17 diagnostic CONNECT accepted before reply\n");
        let _ = sleep(5_000_000_000);
    }
}

pub fn verify_grants(seat: u64, graphics: u64) {
    let d = p::SeatDesc {
        size: 64,
        version: 1,
        operation: 7,
        handle: seat,
        argument: 0,
        rights: p::SEAT_CONSUME,
        output: 0,
        output_bytes: 0,
    };
    // SAFETY: initialized, resident descriptor. Subscription is not a seat control.
    assert_eq!(unsafe { p::seat_control(&d) }, -9);
    for (handle, rights) in [(seat, p::SEAT_CONSUME), (graphics, DISPLAY_RIGHTS)] {
        let grant = p::Attachment { handle, rights };
        let spawn = p::SpawnEnvironmentDesc {
            size: size_of::<p::SpawnEnvironmentDesc>() as u64,
            version: 2,
            flags: 0,
            path: b"/bin/true".as_ptr() as u64,
            path_bytes: 9,
            arguments: 0,
            argument_count: 0,
            grants: &grant as *const _ as u64,
            grant_count: 1,
            environment: 0,
            environment_count: 0,
        };
        // SAFETY: initialized synchronous spawn operands. Child publication must fail.
        assert_eq!(unsafe { p::process_spawn(&spawn as *const _ as u64) }, -13);
    }
    log(b"M17 compositor cannot redelegate seat or graphics PASS\n");
}

pub fn verify_inherited_lease(graphics: u64) -> Result<()> {
    if !first(11) {
        return Ok(());
    }
    let mode = graphics_info(graphics)?;
    let pixels = Mapping::new(mode.frame_bytes as usize)?;
    let frame = p::GraphicsPresent {
        size: 48,
        version: 1,
        generation: mode.generation,
        pixels: pixels.ptr.as_ptr() as u64,
        frame_bytes: mode.frame_bytes,
        flags: 0,
    };
    // SAFETY: the private frame and descriptor remain resident through PRESENT.
    let result = unsafe { p::graphics_present(graphics, &frame) };
    log_error(b"M17 child PRESENT before ACQUIRE result ", result);
    status(result)?;
    // Hand the display back to the compositor's normal acquire-and-paint path.
    status(p::graphics_release(graphics))?;
    Ok(())
}

pub fn admission_start() -> bool {
    let fail = first(5);
    if fail {
        // SAFETY: this diagnostic selector targets only the calling continuation.
        assert_eq!(unsafe { p::raw(0x15e, 10, 3, 0) }, 0);
    }
    fail
}

pub fn admission_end(fail: bool) {
    if fail {
        // SAFETY: private diagnostic control clears the caller's injection.
        assert_eq!(unsafe { p::raw(0x15e, 11, 0, 0) }, 0);
        log(b"M17 diagnostic admission failed before reply\n");
    }
}

// Preserve the opt-in historical resource-recovery fixture. Production
// uses only the allocation outcome. Pre-fund fixture workspace so exact
// recovery compares the same table capacity on both sides.
const FIXTURE_CONNECTIONS: usize = 12;
const FIXTURE_IMAGE_BYTES: usize = 16 * 1024 * 1024;

pub fn reserve_budget_workspace() -> Result<()> {
    if MODE.load(Ordering::Acquire) == 10 {
        SCENE.with(|scene| scene.reserve_capacity(FIXTURE_CONNECTIONS))?;
    }
    Ok(())
}

pub fn connection_limit_reached(slots: &[Slot]) -> bool {
    MODE.load(Ordering::Acquire) == 10
        && slots.iter().filter(|slot| slot.reserved).count() == FIXTURE_CONNECTIONS
}

pub fn charge_image(bytes: usize) -> Result<()> {
    IMAGE_BYTES
        .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
            current
                .checked_add(bytes)
                .filter(|&total| MODE.load(Ordering::Acquire) != 10 || total <= FIXTURE_IMAGE_BYTES)
        })
        .map(|_| ())
        .map_err(|_| -12)
}

pub fn allocate_image(width: usize, height: usize) -> Result<ImageRef> {
    if width != 127 || !first(8) {
        return ImageRef::new(width, height);
    }
    // SAFETY: private diagnostic allocation budget is local to this worker.
    assert_eq!(unsafe { p::raw(0x15e, 10, 0, 0) }, 0);
    let result = ImageRef::new(width, height);
    // SAFETY: clear the diagnostic budget after the covered allocation.
    assert_eq!(unsafe { p::raw(0x15e, 11, 0, 0) }, 0);
    assert!(matches!(result, Err(-12)));
    log(b"M17 diagnostic BEGIN allocation failed\n");
    result
}

pub fn before_present(images: &[Option<ImageRef>], generation: u64) {
    if MODE.load(Ordering::Acquire) == 9
        && let Some(image) = images
            .iter()
            .flatten()
            .find(|i| i.pixels()[0] == 0x0032b1a5)
        && first(9)
    {
        PIN_TARGET.store(image.0.as_ptr() as usize, Ordering::Release);
        log(b"M17 renderer holds original image\n");
        sleep(2_000_000_000).unwrap();
        assert_eq!(image.info().refs.load(Ordering::Acquire), 1);
        assert_eq!(image.pixels()[0], 0x0032b1a5);
        assert!(IMAGE_BYTES.load(Ordering::Acquire) >= image.info().mapping_bytes);
        log(b"M17 renderer pin survived replacement and disconnect\n");
    }
    let image_count = images.iter().flatten().count();
    if image_count < 2 {
        return;
    }
    if !MEASURED.swap(true, Ordering::AcqRel) {
        // SAFETY: marks the next real transfer submission for measurement.
        assert_eq!(unsafe { p::raw(0x160, 10, 0, 0) }, 0);
        // SAFETY: read-only fixture observation has no memory operands.
        let frames = unsafe { p::raw(0x160, 0, 0, 0) };
        log_error(b"M17 diagnostic free frames while presenting ", frames);
        log_error(
            b"M17 diagnostic image bytes while presenting ",
            IMAGE_BYTES.load(Ordering::Acquire) as i64,
        );
        log_error(b"M17 diagnostic geometry generation ", generation as i64);
    }
    let address = DEVICE.load(Ordering::Acquire);
    let (operation, argument) = if first(6) {
        log(b"M17 diagnostic configure invalidate\n");
        (7, 0)
    } else if first(7) {
        log(b"M17 diagnostic configure transport timeout\n");
        (5, 2)
    } else {
        return;
    };
    // SAFETY: these diagnostics arm real driver failure paths on the selected GPU.
    assert_eq!(unsafe { p::raw(0x160, operation, address, argument) }, 0);
}

pub fn image_released(address: usize) {
    if PIN_TARGET
        .compare_exchange(address, 0, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        log(b"M17 retired render pin reclaimed\n");
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Resources {
    frames: i64,
    slots: i64,
    images: usize,
}

pub struct Budget {
    file: Handle,
    phase: u8,
    baseline: [Option<Resources>; 3],
}

impl Budget {
    pub fn new() -> Result<Option<Self>> {
        if MODE.load(Ordering::Acquire) != 10 {
            return Ok(None);
        }
        let file = barrier::open(true)?;
        barrier::signal(&file, 0)?;
        Ok(Some(Self {
            file,
            phase: 0,
            baseline: [None; 3],
        }))
    }

    pub fn sample(&mut self) -> Result<()> {
        let (reserved, committed) = SCENE.with(|s| {
            (
                s.slots.iter().filter(|s| s.reserved).count(),
                s.slots
                    .iter()
                    .filter_map(|s| s.peer.as_ref())
                    .filter(|p| p.image.is_some())
                    .count(),
            )
        });
        if self.phase == 1 && reserved == FIXTURE_CONNECTIONS {
            barrier::signal(&self.file, 2)?;
            self.phase = 2;
            return Ok(());
        }
        if reserved != 1 || committed != 1 || !matches!(self.phase, 0 | 2) {
            return Ok(());
        }
        // SAFETY: these private diagnostic controls drain deferred kernel
        // retirement, then observe the frame and live slab slot totals.
        let balance = unsafe {
            assert_eq!(p::raw(0x160, 9, 0, 0), 0);
            Resources {
                frames: p::raw(0x15e, 5, 0, 0),
                slots: p::raw(0x15e, 6, 0, 0),
                images: IMAGE_BYTES.load(Ordering::Acquire),
            }
        };
        if self.phase == 0 {
            if let Some(slot) = self.baseline.iter_mut().find(|slot| slot.is_none()) {
                *slot = Some(balance);
            }
            if self.baseline.iter().all(|s| s.is_some()) {
                self.phase = 1;
                barrier::signal(&self.file, 1)?;
            }
        } else if self.baseline.contains(&Some(balance)) {
            self.phase = 3;
            log_error(b"M17 connection recovery free frames ", balance.frames);
            log_error(b"M17 connection recovery live slots ", balance.slots);
            log_error(
                b"M17 connection recovery charged image bytes ",
                balance.images as i64,
            );
            log(b"M17 exact connection recovery PASS\n");
            barrier::signal(&self.file, 3)?;
        }
        Ok(())
    }
}

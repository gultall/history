//! Opt-in probes for copied publication and real virtio mode retirement.
//! Production builds fold out the fixture branches.
use super::*;

pub(super) const REJECT_CONFIGURED: bool = option_env!("GULTALL_M36J_REJECT_PROBE").is_some();
pub(super) const LEGACY_RESIZE: bool = option_env!("GULTALL_M36J_LEGACY_RESIZE").is_some();
pub(super) const FAULT: Option<&str> = option_env!("GULTALL_M36I_FAULT");
static PROBED: AtomicBool = AtomicBool::new(false);
static HOLD_REPAINT: AtomicBool = AtomicBool::new(false);
static RECOVER_AFTER: AtomicU64 = AtomicU64::new(0);
static ADMISSION_STEPS: AtomicU64 = AtomicU64::new(0);

fn fresh() -> bool {
    !PROBED.swap(true, Ordering::AcqRel)
}

fn painted(index: usize) -> bool {
    SCENE.with(|scene| {
        scene.slots[index]
            .peer
            .as_ref()
            .and_then(|peer| peer.title)
            .is_some_and(|title| title.text() == b"Paint")
    })
}

fn sparse_patch(bytes: &[u8]) -> bool {
    decode(bytes).is_some_and(|(op, a, b)| {
        let rect = PixelRect::decode(a, b);
        op == PATCH_COMMIT && rect.width <= 256 && rect.height <= 64 && bytes.len() > HEADER
    })
}

pub(super) fn hold_before_patch(index: usize, bytes: &[u8]) {
    if FAULT == Some("reject") && sparse_patch(bytes) && painted(index) && fresh() {
        HOLD_REPAINT.store(true, Ordering::Release);
    }
}

pub(super) fn reject(
    index: usize,
    bytes: &[u8],
    pending: &mut Option<Pending>,
    bulk: bool,
) -> Option<(u64, Result<()>)> {
    if FAULT != Some("reject")
        || !HOLD_REPAINT.load(Ordering::Acquire)
        || decode(bytes) != Some((PATCH_COMMIT, 0, 1 << 32 | 1))
        || bytes.len() != HEADER
        || !painted(index)
    {
        return None;
    }
    let outcome = SCENE.with(|scene| {
        let slot = &scene.slots[index];
        let image = slot.peer.as_ref().unwrap().image.as_ref().unwrap();
        let damage = slot.damage;
        assert!(matches!(
            damage,
            SurfaceDamage::Patch(_) | SurfaceDamage::Full
        ));
        let published = image.0;
        // The malformed envelope fails before update can take the scene lock.
        let result = update(index, bytes, pending, bulk);
        assert_eq!(result, (PATCH_COMMIT, Err(-22)));
        assert_eq!(
            slot.peer.as_ref().unwrap().image.as_ref().unwrap().0,
            published
        );
        assert!(slot.damage == damage && scene.dirty);
        result
    });
    log(b"M36i reject retained image and pending damage\n");
    HOLD_REPAINT.store(false, Ordering::Release);
    REPAINT.signal();
    Some(outcome)
}

pub(super) fn lose_reply(index: usize, bytes: &[u8]) -> bool {
    if !matches!(FAULT, Some("lost" | "lost-admission")) || !sparse_patch(bytes) || !painted(index)
    {
        return false;
    }
    let blue = 0x001765c2u32.to_le_bytes();
    if !bytes[HEADER..].as_chunks::<4>().0.contains(&blue) || !fresh() {
        return false;
    }
    if FAULT == Some("lost-admission") {
        ADMISSION_STEPS.store(3, Ordering::Release);
    }
    log(b"M36i lost publication reply held\n");
    let _ = sleep(REPLY_DEADLINE + TICK * 10);
    true
}

/// Shared commits have sealed pixels rather than inline patch bytes. Match
/// the same identifiable test stroke inside the submitted damaged rectangle.
pub(super) fn shared_loss_candidate(index: usize, image: &ImageRef) -> bool {
    if option_env!("GULTALL_M36J_LOST_SHARED") != Some("1") || !painted(index) {
        return false;
    }
    canvas_has_blue(image)
}

pub(super) fn configured_copy_loss_candidate(index: usize, operation: u64) -> bool {
    if option_env!("GULTALL_M36J_LOST_COPIED") != Some("1")
        || !matches!(operation, COMMIT | PATCH_COMMIT_SERIAL)
        || !painted(index)
    {
        return false;
    }
    let image = SCENE.with(|scene| {
        let peer = scene.slots[index].peer.as_ref()?;
        peer.image_serial?;
        peer.image.clone()
    });
    image.as_ref().is_some_and(canvas_has_blue)
}

fn canvas_has_blue(image: &ImageRef) -> bool {
    // The palette contains blue before the stroke. Restrict the trigger to
    // the canvas, including when a concurrent UI edit required full damage.
    let width = image.info().width;
    let right = width.saturating_sub(120);
    if right <= 8 {
        return false;
    }
    image
        .pixels()
        .chunks_exact(width)
        .skip(124)
        .any(|row| row[8..right].contains(&0x001765c2))
}

/// Hold the test stroke before publication while the real desktop resizes
/// the window twice. The worker waits outside the scene lock.
pub(super) fn hold_configure_round_trip(index: usize, update: &Pending) -> bool {
    if (option_env!("GULTALL_M36J_STALE_PROBE") != Some("1") && !LEGACY_RESIZE)
        || !painted(index)
        || !canvas_has_blue(&update.image)
        || !fresh()
    {
        return false;
    }
    let (original, prior) = SCENE.with(|scene| {
        assert_eq!(
            scene.windows.configure(index).map(|c| c.serial),
            update.serial
        );
        let image = scene.slots[index]
            .peer
            .as_ref()
            .unwrap()
            .image
            .clone()
            .unwrap();
        assert!(!canvas_has_blue(&image));
        (scene.windows.extent(index).unwrap(), image)
    });
    log(b"M36j holding publication across configure round trip\n");
    let deadline = p::monotonic_time() + REPLY_DEADLINE.saturating_sub(35 * TICK);
    let mut resized = false;
    loop {
        let returned = SCENE.with(|scene| {
            let current = scene.windows.extent(index).unwrap();
            let peer = scene.slots[index].peer.as_ref().unwrap();
            assert!(peer.image.as_ref().unwrap().same_storage(&prior));
            if let Some(serial) = update.serial {
                scene.windows.configure(index).unwrap().serial >= serial + 2 && current == original
            } else {
                resized |= current != original;
                resized && current == original
            }
        });
        if returned {
            log(b"M36j configure round trip retained old image\n");
            // Let the driver sample the re-exposed old image.
            let _ = sleep(25 * TICK);
            return true;
        }
        assert!(p::monotonic_time() < deadline);
        let _ = sleep(TICK);
    }
}

/// Called during the scene swap, before any renderer can consume its damage.
pub(super) fn hold_configured_damage(title: Option<Title>, patch: Option<PixelRect>) {
    if REJECT_CONFIGURED
        && title.is_some_and(|title| title.text() == b"Paint")
        && patch.is_some_and(|rect| rect.width <= 256 && rect.height <= 64)
        && fresh()
    {
        HOLD_REPAINT.store(true, Ordering::Release);
    }
}

pub(super) struct PendingRejection {
    index: usize,
    image: ImageRef,
    revision: u64,
    damage: SurfaceDamage,
}

impl PendingRejection {
    pub(super) fn capture(index: usize, request: Option<(u64, u64, u64)>) -> Option<Self> {
        if !REJECT_CONFIGURED
            || !HOLD_REPAINT.load(Ordering::Acquire)
            || !matches!(request, Some((SURFACE_COMMIT | BEGIN_PATCH_SERIAL, a, b))
                if a == u32::MAX as u64 && b == Configure::extent(1, 1))
            || !painted(index)
        {
            return None;
        }
        SCENE.with(|scene| {
            let slot = &scene.slots[index];
            let image = slot.peer.as_ref().unwrap().image.as_ref().unwrap();
            assert!(scene.dirty && slot.damage != SurfaceDamage::None);
            Some(Self {
                index,
                image: image.clone(),
                revision: image.info().revision.load(Ordering::Relaxed),
                damage: slot.damage,
            })
        })
    }

    pub(super) fn finish(self, code: i64) {
        assert_eq!(code, -22);
        SCENE.with(|scene| {
            let slot = &scene.slots[self.index];
            let current = slot.peer.as_ref().unwrap().image.as_ref().unwrap();
            assert!(current.same_storage(&self.image));
            assert_eq!(
                current.info().revision.load(Ordering::Relaxed),
                self.revision
            );
            assert!(scene.dirty && slot.damage == self.damage);
        });
        log(b"M36j reject retained image and pending damage\n");
        HOLD_REPAINT.store(false, Ordering::Release);
        REPAINT.signal();
    }
}

pub(super) fn hold_session_grant(index: usize, image: &ImageRef) {
    if option_env!("GULTALL_M36J_SESSION_PIN") != Some("1")
        || !painted(index)
        || !canvas_has_blue(image)
        || image.info().external.is_none()
        || !fresh()
    {
        return;
    }
    let mapping = image.info().external.as_ref().unwrap();
    // SAFETY: this pending image still owns its exact immutable mapping.
    let pages = unsafe { p::raw(0x160, 11, mapping.ptr.as_ptr() as u64, mapping.size as u64) };
    assert_eq!(pages as u64, mapping.size as u64 / 4096);
    log(b"M36j holding an unpublished grant during logout\n");
    // Termination must retire this address space before the next login.
    let _ = sleep(IDLE_DEADLINE * 6);
    panic!("session replacement did not retire the held grant");
}

pub(super) fn hold_renderer_read(render: &RenderStorage) -> Option<(usize, u64, u64)> {
    if option_env!("GULTALL_M36J_RENDER_PIN") != Some("1") {
        return None;
    }
    let index = render.next.windows.active?;
    let chrome = render.next.layers[index]?.chrome?;
    let image = render.images[index].as_ref()?;
    let mapping = image.info().external.as_ref()?;
    if chrome.title.text() != b"Paint" || !canvas_has_blue(image) || !fresh() {
        return None;
    }
    let address = mapping.ptr.as_ptr() as u64;
    let length = mapping.size as u64;
    // SAFETY: this renderer pin keeps the inspected read mapping live.
    let pages = status(unsafe { p::raw(0x160, 11, address, length) }).unwrap();
    let before = image_checksum(image);
    log(b"M36j renderer sleeping with a published read pin\n");
    let deadline = p::monotonic_time() + IDLE_DEADLINE * 2;
    loop {
        let detached = image.info().refs.load(Ordering::Acquire) == 1;
        // SAFETY: the pin still owns the exact mapping established above.
        let sole_reader = status(unsafe { p::raw(0x160, 12, address, length) }).unwrap() != 0;
        if detached && sole_reader {
            break;
        }
        assert!(
            p::monotonic_time() < deadline,
            "renderer fixture producer remained live"
        );
        sleep(TICK * 10).unwrap();
    }
    // Exercise fresh resident pages while the scanout thread owns the sole
    // surviving read mapping. Leave the last sample to normal composition.
    let pressure = Mapping::new(mapping.size * 32).unwrap();
    // SAFETY: this continuation exclusively owns the entire pressure mapping.
    unsafe { pressure.ptr.as_ptr().write_bytes(0x7b, pressure.size) };
    assert_eq!(image_checksum(image), before);
    // SAFETY: the diagnostic reads its own witnessed backing release counter.
    assert_eq!(unsafe { p::raw(0x160, 13, 0, 0) }, 0);
    drop(pressure);
    Some((index, before, pages))
}

fn image_checksum(image: &ImageRef) -> u64 {
    image.pixels().iter().fold(0u64, |checksum, pixel| {
        checksum.rotate_left(3) ^ u64::from(*pixel)
    })
}

/// Called after the sampled image's final normal composition read.
pub(super) fn renderer_read_finished(probe: Option<(usize, u64, u64)>, render: &mut RenderStorage) {
    if let Some((index, checksum, pages)) = probe {
        let image = render.images[index].take().unwrap();
        assert_eq!(image_checksum(&image), checksum);
        drop(image);
        // SAFETY: qualification reads only the completed backing witness.
        assert_eq!(status(unsafe { p::raw(0x160, 13, 0, 0) }).unwrap(), pages);
        log(b"M36j renderer read and reclaimed the sole shared backing\n");
    }
}

pub(super) fn lose_shared_reply(candidate: bool) -> bool {
    if !candidate || !fresh() {
        return false;
    }
    log(b"M36i lost publication reply held\n");
    let _ = sleep(REPLY_DEADLINE + TICK * 10);
    true
}

/// The diagnostic guest opens only Paint during recovery. Refuse the next two
/// managed root endpoint allocations, then record when admission resumes.
pub(super) fn refuse_admission(options: u64) -> bool {
    if FAULT != Some("lost-admission") {
        return false;
    }
    let Ok(step) =
        ADMISSION_STEPS.try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
    else {
        return false;
    };
    let result = if step > 1 { "refused" } else { "allowed" };
    let mode = if options & CONNECTION_BULK != 0 {
        "bulk"
    } else {
        "copied"
    };
    let mut trace = graphics_trace::Trace::new();
    trace.record(format_args!(
        "admission {result} {mode} {}",
        p::monotonic_time()
    ));
    step > 1
}

pub(super) fn repaint_held() -> bool {
    HOLD_REPAINT.load(Ordering::Acquire)
}

pub(super) fn repaint_probe(
    visual: &Visual,
    updates: &[SurfaceDamage],
    damage: &mut damage::Damage,
) -> bool {
    if FAULT != Some("interrupt") {
        return false;
    }
    let Some(index) = visual.windows.active else {
        return false;
    };
    if !visual.layers[index].is_some_and(|layer| {
        layer
            .chrome
            .is_some_and(|chrome| chrome.title.text() == b"Paint")
    }) || !matches!(updates[index], SurfaceDamage::Patch(rect) if rect.w <= 256 && rect.h <= 64)
    {
        return false;
    }
    if damage.regions().len() == 1 {
        // Force an exposure in a disjoint corner if the pointer and brush
        // already coalesced into one region.
        damage.add(Rect::new(0, 0, 4, 4));
    }
    damage.regions().len() == 2 && fresh()
}

pub(super) fn interrupt(revision: u64) {
    assert_ne!(revision, 0);
    RECOVER_AFTER.store(revision, Ordering::Release);
    // SAFETY: qualification only. Operation 4 marks the actual virtio GPU at
    // 00:03.0 in the installed QEMU topology as having changed display mode.
    // The second normal GraphicsPresentRegion must then reject the old lease.
    assert_eq!(unsafe { p::raw(0x160, 4, 0x001800, 0) }, 0);
}

pub(super) fn before_recovery_snapshot() -> Result<()> {
    if FAULT != Some("interrupt") {
        return Ok(());
    }
    let previous = RECOVER_AFTER.swap(0, Ordering::AcqRel);
    if previous == 0 {
        return Ok(());
    }
    log(b"M36i mode reacquired awaiting concurrent Paint edit\n");
    let deadline = p::monotonic_time().saturating_add(REPLY_DEADLINE + 1_000_000_000);
    loop {
        if SCENE.with(|scene| {
            scene
                .slots
                .iter()
                .filter_map(|slot| slot.peer.as_ref())
                .any(|peer| {
                    peer.title.is_some_and(|title| title.text() == b"Paint")
                        && peer.image.as_ref().is_some_and(|image| {
                            image.info().revision.load(Ordering::Relaxed) > previous
                        })
                })
        }) {
            log(b"M36i concurrent Paint edit committed before recovery snapshot\n");
            return Ok(());
        }
        if p::monotonic_time() >= deadline {
            return Err(-110);
        }
        sleep(TICK)?;
    }
}

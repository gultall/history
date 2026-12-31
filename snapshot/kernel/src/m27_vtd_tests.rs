//! QEMU-only guest fixture. The EDU device performs each actual DMA request.
use crate::{
    acpi, arch,
    block::{Device, WriteError},
    clock,
    dma::{Access, ActiveDomain, InjectedInvalidation, Platform},
    heap::Owned,
    log,
    pci::{Function, Region},
    sync::Lock,
    task,
    usb::{storage::Storage, xhci::Prepared},
};

const EDU: u32 = 0x11e8_1234;
const CARD_BUFFER: u64 = 0x40000;

fn map(function: Function) -> Region {
    assert_eq!(function.read(0), EDU);
    let bar = function.bars().expect("EDU BAR")[0];
    let region = bar.region(0, 0xa0).expect("EDU MMIO");
    function.write_word(4, (function.word(4) & !4) | 2);
    region
}

fn transfer(io: Region, source: u64, destination: u64, command: u64) {
    io.w64(0x80, source);
    io.w64(0x88, destination);
    io.w64(0x90, 4);
    io.w64(0x98, command);
    let deadline = clock::monotonic_ns().unwrap() + 1_000_000_000;
    while io.r64(0x98) & 1 != 0 {
        assert!(clock::monotonic_ns().unwrap() < deadline, "EDU DMA timeout");
        core::hint::spin_loop();
    }
}

static DISK: Lock<Option<Owned<(Storage, ActiveDomain, ActiveDomain)>>> = Lock::new(None);

fn xhci(function: Function, dmar: &[u8]) {
    let edu = Function(0x0e << 11);
    let edu_io = map(edu);
    let controller = Prepared::new(function).expect("prepare xHCI");
    let mut dma = Platform::new(dmar).expect("prepare xHCI VT-d");
    let mut domain = dma.domain(function).expect("xHCI requester domain");
    let secondary_domain = dma.domain(edu).expect("secondary requester domain");
    let mut controller = controller.fund(&mut domain).expect("xHCI queue pages");
    dma.attach(domain).expect("attach xHCI domain");
    dma.attach(secondary_domain)
        .expect("attach secondary domain");
    // SAFETY: this QEMU configuration boots from SATA snapshot media and
    // firmware I/O is complete. The xHCI controller and EDU requester were
    // stopped with bus mastering disabled before publishing their domains.
    let dma = unsafe { dma.activate().expect("activate xHCI VT-d") };
    let active = dma.domain(function).expect("active xHCI domain");
    let secondary = dma.domain(edu).expect("active secondary domain");
    // Trigger an unmapped DMA fault from the secondary requester on the same
    // VT-d unit without polling first, leaving its record pending when xHCI starts.
    edu.write_word(4, edu.word(4) | 4);
    transfer(edu_io, CARD_BUFFER, gultall_core::PAGE, 3);
    edu.write_word(4, edu.word(4) & !4);
    if let Err(error) = controller
        .start(dma.domain(function).expect("xHCI activation token"))
        .and_then(|()| controller.qualify_rings())
    {
        let _ = controller.stop();
        panic!("xHCI command ring qualification: {error:?}");
    }
    assert!(!active.faulted());
    assert_eq!(secondary.fault_status() & 3, 2);
    log!("M45e VT-d secondary requester fault isolated PASS\n");
    log!("M27 xHCI VT-d ring wrap PASS\n");
    let disk = Storage::probe(controller, None).expect("enumerate USB block device");
    *DISK.lock() = Some(Owned::new((disk, active, secondary)).expect("pin USB test device"));
}

pub(crate) fn start_storage_worker() -> Result<bool, gultall_core::Error> {
    if DISK.lock().is_none() {
        return Ok(false);
    }
    let worker = task::construct_worker(qualify_storage as *const () as u64)?;
    // SAFETY: private Ready worker, and DISK remains pinned until it takes it.
    unsafe { task::publish_worker(worker) };
    Ok(true)
}

extern "C" fn qualify_storage() -> ! {
    use gultall_core::{Error, block::BlockError};
    let mut backing = DISK.lock().take().expect("USB block fixture");
    let (disk, active, secondary) = &mut *backing;
    let device: &dyn Device = disk;
    assert_eq!(device.geometry().logical_size, 512);
    assert!(device.geometry().blocks > 32);
    assert_eq!(
        device.write(device.geometry().blocks, &[0; 512]),
        Err(WriteError::NotSubmitted(BlockError::InvalidRange))
    );
    let mut block = [0; 512];
    device.read(0, &mut block).expect("USB root read");
    assert_eq!(&block[..b"gultall-bot".len()], b"gultall-bot");
    qualify_write(device);
    assert!(!active.faulted());
    log!("M45e healthy xHCI I/O after secondary fault PASS\n");
    secondary.inject_invalidation_failure(InjectedInvalidation::Timeout);
    // SAFETY: EDU DMA completed and bus mastering is off; no CPU uses its pages.
    assert_eq!(unsafe { secondary.retire(true) }, Err(Error::Timeout));
    assert_eq!(active.fault_status() & 3, 1);
    assert!(active.faulted());
    // SAFETY: same retired requester; repeated retirement must keep failing.
    assert_eq!(unsafe { secondary.retire(true) }, Err(Error::Unsupported));
    log!("M45e VT-d invalidation timeout reaches sibling domain PASS\n");
    // The xHCI retirement on the failed unit keeps its backing pinned and reports failure.
    assert!(disk.stop().is_err());
    log!("M27 BOT capacity, read, write and flush PASS\n");
    log!("M27 xHCI block device qualification PASS\n");
    drop(backing);
    task::finish_worker()
}

fn qualify_write(device: &dyn Device) {
    // One block beyond the bounce page exercises two SCSI commands.
    let mut bytes = [0; gultall_core::PAGE as usize + 512];
    const START: &[u8] = b"gultall-usb";
    const END: &[u8] = b"gultall-end";
    bytes[..START.len()].copy_from_slice(START);
    bytes[4096..4096 + END.len()].copy_from_slice(END);
    device.write(1, &bytes).expect("USB block write");
    device.flush().expect("USB block flush");
    bytes.fill(0xff);
    device.read(1, &mut bytes).expect("USB block readback");
    assert_eq!(&bytes[..START.len()], START);
    assert_eq!(&bytes[4096..4096 + END.len()], END);
    assert!(
        bytes[START.len()..4096]
            .iter()
            .chain(&bytes[4096 + END.len()..])
            .all(|&byte| byte == 0)
    );
}

pub(crate) fn run() {
    const INPUT: u32 = 0x7c12_54e9;
    const SENTINEL: u32 = 0x1287_aa42;
    const DISTINCT: u32 = 0x5a3c_0f96;
    let dmar = acpi::tables()
        .find(|t| &t[..4] == b"DMAR")
        .expect("DMAR fixture");
    let xhci_function = Function(0x14 << 11);
    if xhci_function.read(8) >> 8 == 0x0c_03_30 {
        xhci(xhci_function, dmar);
        return;
    }
    let device = Function(0x0e << 11);
    let other = Function(0x0f << 11);
    let witness = Function(0x10 << 11);
    let io = map(device);
    let other_io = map(other);
    let mut dma = Platform::new(dmar).expect("prepare VT-d");
    let mut domain = dma.domain(device).expect("first requester domain");
    let send = domain.page(Access::Read).expect("read-only DMA page");
    let recv = domain.page(Access::Write).expect("write-only DMA page");
    let shared = domain.page(Access::ReadWrite).expect("shared DMA page");
    let marker = domain.page(Access::Read).expect("distinct-word DMA page");
    let mut second = dma.domain(other).expect("second requester domain");
    let other_recv = second.page(Access::Write).expect("second receive page");
    let third = dma.domain(witness).expect("witness requester domain");
    dma.attach(domain).expect("attach first domain");
    let mut duplicate = dma.domain(device).expect("duplicate preparation");
    duplicate
        .page(Access::Read)
        .expect("discard unpublished page");
    assert_eq!(dma.attach(duplicate), Err(gultall_core::Error::Invalid));
    dma.attach(second).expect("attach second domain");
    dma.attach(third).expect("attach witness domain");
    // SAFETY: mappings belong to this private domain. Both EDU requesters
    // are disabled until after activation. The fixture has no running devices
    // once firmware's boot I/O is complete and uses a snapshot boot disk.
    let dma = unsafe {
        send.cpu_ptr::<u32>().write_volatile(INPUT);
        recv.cpu_ptr::<u32>().write_volatile(SENTINEL);
        marker.cpu_ptr::<u32>().write_volatile(DISTINCT);
        other_recv.cpu_ptr::<u32>().write_volatile(SENTINEL);
        dma.activate().expect("activate VT-d")
    };
    let active = dma.domain(device).expect("first active domain");
    assert!(dma.domain(other).unwrap().owns(other, &other_recv));
    device.write_word(4, device.word(4) | 4);
    transfer(io, send.device_addr(), CARD_BUFFER, 1);
    transfer(io, CARD_BUFFER, recv.device_addr(), 3);
    transfer(io, CARD_BUFFER, shared.device_addr(), 3);
    // SAFETY: each transfer has completed and its destination is still pinned.
    unsafe {
        assert_eq!(recv.cpu_ptr::<u32>().read_volatile(), INPUT);
        assert_eq!(shared.cpu_ptr::<u32>().read_volatile(), INPUT);
    }
    assert_eq!(active.fault_status() & 3, 0);
    log!("M27 VT-d mapped transfer PASS\n");

    other.write_word(4, other.word(4) | 4);
    transfer(other_io, CARD_BUFFER, other_recv.device_addr(), 3);
    assert_eq!(active.fault_status() & 3, 0);
    // SAFETY: both requests completed and their backing remains active.
    unsafe {
        assert_eq!(other_recv.cpu_ptr::<u32>().read_volatile(), 0);
        assert_eq!(send.cpu_ptr::<u32>().read_volatile(), INPUT);
    }
    transfer(other_io, CARD_BUFFER, recv.device_addr(), 3);
    other.write_word(4, other.word(4) & !4);
    // SAFETY: completion observed and destination is still pinned.
    assert_eq!(unsafe { recv.cpu_ptr::<u32>().read_volatile() }, INPUT);
    assert_eq!(active.fault_status() & 3, 0);
    assert_eq!(dma.domain(other).unwrap().fault_status() & 3, 2);
    log!("M27 VT-d second requester blocked PASS\n");

    transfer(io, marker.device_addr(), CARD_BUFFER, 1);
    transfer(io, CARD_BUFFER, send.device_addr(), 3);
    transfer(io, CARD_BUFFER, shared.device_addr(), 3);
    device.write_word(4, device.word(4) & !4);
    // SAFETY: all transfers completed and backing remains pinned. The card
    // buffer held DISTINCT (confirmed via shared), which differs from send's
    // INPUT, so a permitted write to the read-only page would be detected.
    // send also shares its IOVA with other_recv; neither backing may change.
    // QEMU denies writes to a cached read-only entry without recording a
    // fault, so this check relies on the unchanged backing data.
    unsafe {
        assert_eq!(shared.cpu_ptr::<u32>().read_volatile(), DISTINCT);
        assert_eq!(send.cpu_ptr::<u32>().read_volatile(), INPUT);
        assert_eq!(other_recv.cpu_ptr::<u32>().read_volatile(), 0);
    }
    log!("M27 VT-d read-only permission PASS\n");

    let revoked_address = recv.device_addr();
    // SAFETY: both EDU DMA engines completed, bus mastering is off,
    // and no CPU accesses first-domain pages after retirement.
    unsafe { active.retire(true) }.expect("retire first domain after DMA");
    assert!(dma.domain(device).is_none());
    assert!(dma.domain(other).unwrap().owns(other, &other_recv));
    // A diagnostic requester can issue DMA even after retirement. The
    // fault status must report that the revoked context denies this request.
    active.clear_faults();
    assert_eq!(active.fault_status() & 3, 0);
    device.write_word(4, device.word(4) | 4);
    transfer(io, CARD_BUFFER, revoked_address, 3);
    device.write_word(4, device.word(4) & !4);
    assert_ne!(active.fault_status() & 2, 0);
    log!("M29a VT-d retirement and duplicate attachment PASS\n");

    let other_active = dma.domain(other).unwrap();
    let witness_active = dma.domain(witness).unwrap();
    assert_eq!(witness_active.fault_status() & 3, 0);
    other_active.inject_invalidation_failure(InjectedInvalidation::Rejected);
    // SAFETY: other's DMA completed, bus mastering is off, and no CPU accesses
    // other_recv after retirement.
    let rejected = unsafe { other_active.retire(true) };
    assert_eq!(rejected, Err(gultall_core::Error::Unsupported));
    assert_eq!(witness_active.fault_status() & 3, 1);
    // SAFETY: same retired requester; repeated retirement must keep failing.
    let repeated = unsafe { other_active.retire(true) };
    assert_eq!(repeated, Err(gultall_core::Error::Unsupported));
    // SAFETY: first domain already completed retirement earlier.
    assert_eq!(unsafe { active.retire(true) }, Ok(()));
    log!("M45e VT-d rejected invalidation reaches sibling domain PASS\n");
    arch::halt();
}

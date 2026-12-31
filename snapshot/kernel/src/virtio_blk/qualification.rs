//! Exercise the real descriptor and completion code with privately owned CPU
//! pages. These synthetic addresses are inspected and never sent to hardware.
use super::*;

pub(super) fn mapped_queue(ctx: &Context, config: Config) {
    let mapping = |direction, n, align| {
        let mut m = ctx.map(direction, n, align).unwrap();
        m.address += 1 << 40;
        m
    };
    let rings = Rings {
        desc: mapping(Direction::DeviceRead, 128, 16),
        avail: mapping(Direction::SharedRing, 32, 2),
        used: mapping(Direction::DeviceWrite, 128, 4),
    };
    let regs = crate::memory::kernel_va::Page::alloc().unwrap();
    let common = crate::pci::Region {
        base: regs.ptr::<u8>() as u64,
        len: 64,
    };
    rings.configure(common);
    for (at, m) in [(32, &rings.desc), (40, &rings.avail), (48, &rings.used)] {
        let programmed = u64::from(common.r32(at)) | u64::from(common.r32(at + 4)) << 32;
        assert_eq!(programmed, m.address);
        assert_ne!(programmed, m.frame.physical().value());
    }
    let mut s = State {
        config,
        scenario: Scenario::Normal,
        last_head: 0,
        rings: Some(rings),
        active: core::array::from_fn(|_| None),
        outstanding: 0,
        avail: u16::MAX - 1,
        used: u16::MAX - 1,
        online: true,
        recovering: false,
        checking: false,
        dirty: false,
        worker_waiting: false,
        worker: ptr::null_mut(),
        readers: WaitQueue::new(),
    };
    let request = |marker: u8, segments: usize| {
        let header = mapping(Direction::DeviceRead, 16, 8);
        let data = core::array::from_fn(|i| {
            (i < segments).then(|| mapping(Direction::DeviceWrite, 512, 1))
        });
        for (i, page) in data[..segments].iter().flatten().enumerate() {
            page.write(0, marker + i as u8);
        }
        let status = mapping(Direction::DeviceWrite, 1, 1);
        status.write(0, 0u8);
        let indirect = (segments > 1).then(|| {
            let table = mapping(Direction::DeviceRead, (segments + 2) * 16, 16);
            indirect_data_chain(&table, &header, &data[..segments], &status);
            table
        });
        Strong::new(Request {
            operation: Operation::Read,
            header,
            data,
            indirect,
            status,
            result: AtomicI8::new(0),
            waiter: AtomicPtr::new(ptr::null_mut()),
        })
        .unwrap()
    };
    let first = request(1, 1);
    let second = request(2, 2);
    let check = |table: &Mapping, i, mapped: &Mapping, flags, next| {
        let at = 16 * i;
        let bus = table.read::<u64>(at);
        assert_eq!(bus, mapped.address);
        assert_ne!(bus, mapped.frame.physical().value());
        assert_eq!(table.read::<u32>(at + 8), mapped.bytes as u32);
        assert_eq!(table.read::<u16>(at + 12), flags);
        assert_eq!(table.read::<u16>(at + 14), next);
    };
    for (slot, r) in [(0, &first), (1, &second)] {
        let rings = s.rings.as_ref().unwrap();
        rings.chain(slot * 3, r);
        if let Some(table) = &r.indirect {
            check(&rings.desc, slot * 3, table, 4, 0);
            check(table, 0, &r.header, 1, 1);
            check(table, 1, r.data[0].as_ref().unwrap(), 3, 2);
            check(table, 2, r.data[1].as_ref().unwrap(), 3, 3);
            check(table, 3, &r.status, 2, 0);
        } else {
            check(&rings.desc, 0, &r.header, 1, 1);
            check(&rings.desc, 1, r.data[0].as_ref().unwrap(), 3, 2);
            check(&rings.desc, 2, &r.status, 2, 0);
        }
        s.active[slot] = Some(Active {
            request: r.clone(),
            started: 0,
            expires: u64::MAX,
        });
        s.outstanding += 1;
    }
    let finish = |s: &mut State, head: u32, len: u32| {
        let ring = &s.rings.as_ref().unwrap().used;
        let at = 4 + 8 * usize::from(s.used % 8);
        ring.write(at, head);
        ring.write(at + 4, len);
        ring.write(2, s.used.wrapping_add(1));
        s.complete(8)
    };
    assert!(finish(&mut s, 3, 1026).is_err());
    let done = finish(&mut s, 3, 1025).unwrap().unwrap();
    assert_eq!(done.request.data[0].as_ref().unwrap().read::<u8>(0), 2);
    assert_eq!(done.request.data[1].as_ref().unwrap().read::<u8>(0), 3);
    crate::log!("M22 indirect read chain and segmented completion PASS\n");
    assert_eq!(second.result.load(Ordering::Acquire), 1);
    assert_eq!(first.result.load(Ordering::Acquire), 0);
    // A duplicate while head 3 is free must leave the remaining owner intact.
    assert!(finish(&mut s, 3, 513).is_err());
    assert_eq!(s.outstanding, 1);
    s.rings
        .as_ref()
        .unwrap()
        .used
        .write(2, s.used.wrapping_add(2));
    assert!(s.complete(8).is_err());
    assert_eq!(s.outstanding, 1);
    assert!(finish(&mut s, 0, 514).is_err());
    let done = finish(&mut s, 0, 513).unwrap().unwrap();
    assert_eq!(s.used, 0);
    assert_eq!(done.request.data[0].as_ref().unwrap().read::<u8>(0), 1);
    for (len, status) in [(512, 0u8), (513, 1u8), (1, 2u8), (513, 0u8)] {
        let r = request(3, 1);
        r.status.write(0, status);
        s.active[0] = Some(Active {
            request: r.clone(),
            started: 0,
            expires: u64::MAX,
        });
        s.outstanding = 1;
        finish(&mut s, 0, len).unwrap().unwrap();
        assert_eq!(
            r.result.load(Ordering::Acquire),
            if len == 513 && status == 0 { 1 } else { -1 }
        );
    }
    // Publish one real used-ring completion before dispatching the worker
    // after both deadlines. The other request has no completion to consume.
    for slot in 0..2 {
        let r = request(4, 1);
        r.status.write(0, 0u8);
        s.active[slot] = Some(Active {
            request: r,
            started: 0,
            expires: 10,
        });
        s.outstanding += 1;
    }
    let ring = &s.rings.as_ref().unwrap().used;
    let at = 4 + 8 * usize::from(s.used % 8);
    ring.write(at, 0u32);
    ring.write(at + 4, 513u32);
    ring.write(2, s.used.wrapping_add(1));
    let done = s.complete_or_timeout(8, || Ok(11)).unwrap().unwrap();
    assert_eq!(done.request.result.load(Ordering::Acquire), 1);
    assert!(matches!(
        s.complete_or_timeout(8, || Ok(11)),
        Err(Error::Timeout)
    ));
    assert_eq!(s.outstanding, 1);
    crate::log!(
        "M22 delayed worker accepts a published completion and times out an outstanding request PASS\n"
    );
    crate::log!(
        "M22 mapped addresses, reordered completion, wrap, free head and error statuses PASS\n"
    );
}

/// Fixed PCI slots belong to the opt-in qualification machine only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub(crate) enum Scenario {
    Normal,
    Silent,
    Quarantine,
    Duplicate,
    Advance,
    Resize,
    MapFailure,
    Denied,
    Activation,
    Unstable,
    BadLength,
    Reorder,
    Wrap,
    Writable,
}
impl Scenario {
    pub(crate) fn for_function(f: Function) -> Self {
        match f.0 {
            0x8000 => Self::Silent,
            0x8800 => Self::Quarantine,
            0x9000 => Self::Duplicate,
            0x9800 => Self::Advance,
            0xa000 => Self::Resize,
            0xa800 => Self::MapFailure,
            0xb000 => Self::Denied,
            0xb800 => Self::Activation,
            0xc000 => Self::Unstable,
            0xc800 => Self::BadLength,
            0xd000 => Self::Reorder,
            0xd800 => Self::Wrap,
            0xe000 => Self::Writable,
            _ => Self::Normal,
        }
    }
    pub(super) fn silent(self) -> bool {
        matches!(self, Self::Silent | Self::Quarantine)
    }
}

/// Sequence numbers reflect genuine device writes. Only the private observation
/// is perturbed, after DMA completion or while withholding its notification.
pub(super) fn observed_advance(s: &State, advance: u16) -> u16 {
    match s.scenario {
        Scenario::Silent | Scenario::Quarantine => 0,
        Scenario::Advance if s.outstanding == 2 && advance != 0 => 3,
        Scenario::Duplicate | Scenario::Advance | Scenario::BadLength | Scenario::Reorder
            if s.used == 0 && (s.outstanding < 2 || advance < 2) =>
        {
            0
        }
        Scenario::Resize if s.used == 1 => 0,
        Scenario::Reorder if s.used == 1 && !PEER_RETURNED.load(Ordering::Acquire) => 0,
        _ => advance,
    }
}
pub(super) fn observed_entry(s: &State, depth: u16, head: usize, len: usize) -> (usize, usize) {
    match s.scenario {
        Scenario::BadLength => (head, PAGE + 32),
        Scenario::Duplicate if s.used == 1 => (s.last_head, len),
        Scenario::Reorder if s.used < 2 => {
            let at = 4 + usize::from((1 - s.used) % depth) * 8;
            let ring = &s.rings.as_ref().unwrap().used;
            (
                ring.read::<u32>(at) as usize,
                ring.read::<u32>(at + 4) as usize,
            )
        }
        _ => (head, len),
    }
}

pub(super) fn omitted(f: Function, pci: &Pci) {
    if matches!(
        Scenario::for_function(f),
        Scenario::Denied | Scenario::Unstable
    ) {
        assert!(super::find(f).is_none());
        assert_eq!(f.word(4) & 4, 0);
        assert_eq!(pci.common.r16(28), 0);
        crate::log!(
            "M22 {:?} omitted before DMA PASS\n",
            Scenario::for_function(f)
        );
    }
}
pub(super) fn after_reset(disk: &Disk, ack: bool) {
    let s = disk.state.lock();
    match s.scenario {
        Scenario::Silent
        | Scenario::Quarantine
        | Scenario::Duplicate
        | Scenario::Advance
        | Scenario::Resize
        | Scenario::BadLength => {
            assert_eq!(
                crate::system_reports::platform::msix_mask(disk.vector),
                Some(true)
            );
            if let Some(vector) = disk.config_vector {
                assert_eq!(
                    crate::system_reports::platform::msix_mask(vector),
                    Some(true)
                );
            }
            assert_eq!(ack, s.scenario != Scenario::Quarantine);
            assert_eq!(s.rings.is_none(), ack);
            assert_eq!(s.active.iter().all(Option::is_none), ack);
            let retained = if !ack {
                let rings = s.rings.as_ref().unwrap();
                let r = &s.active[0].as_ref().unwrap().request;
                // The quarantine case submits a single-sector direct read.
                assert!(r.indirect.is_none() && r.data[1..].iter().all(Option::is_none));
                Some(
                    [
                        &rings.desc,
                        &rings.avail,
                        &rings.used,
                        &r.header,
                        r.data[0].as_ref().unwrap(),
                        &r.status,
                    ]
                    .map(|m| (m.address, m.frame.physical().value())),
                )
            } else {
                None
            };
            if s.scenario == Scenario::Resize {
                assert_eq!(s.avail, 2);
            }
            let scenario = s.scenario;
            drop(s);
            if scenario.silent() {
                let until = config_deadline().unwrap();
                while LIVE[scenario as usize].load(Ordering::Acquire) != if ack { 0 } else { 6 } {
                    assert!(clock::monotonic_ns().unwrap() < until);
                    core::hint::spin_loop()
                }
            }
            if let Some(retained) = retained {
                let fresh = disk.dma.map(Direction::DeviceWrite, PAGE, 1).unwrap();
                assert!(retained.iter().all(|&(bus, physical)| bus != fresh.address
                    && physical != fresh.frame.physical().value()));
            }
            crate::log!("M22 {:?} reset ack={} ownership PASS\n", scenario, ack);
        }
        _ => {}
    }
}

static UNSTABLE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub(super) fn register_config(f: Function, pci: &Pci) {
    if Scenario::for_function(f) == Scenario::Unstable {
        UNSTABLE.store(pci.common.base, Ordering::Release)
    }
}
pub(super) fn unstable(pci: &Pci) -> bool {
    UNSTABLE.load(Ordering::Acquire) == pci.common.base
}

use core::sync::atomic::{AtomicBool, AtomicUsize};
static LIVE: [AtomicUsize; Scenario::Writable as usize + 1] =
    [const { AtomicUsize::new(0) }; Scenario::Writable as usize + 1];
static PEER_RETURNED: AtomicBool = AtomicBool::new(false);
pub(super) fn mapped(s: Scenario) {
    LIVE[s as usize].fetch_add(1, Ordering::Relaxed);
}
impl Drop for Mapping {
    fn drop(&mut self) {
        LIVE[self.scenario as usize].fetch_sub(1, Ordering::Relaxed);
    }
}

pub(super) fn activation_window(disk: &Disk) {
    if Scenario::for_function(disk.dma.function) != Scenario::Activation {
        return;
    }
    let capacity = disk.pci.config.r32(0);
    crate::log!("M22 activation waiting for resize\n");
    while disk.pci.config.r32(0) == capacity {
        assert!(clock::monotonic_ns().unwrap() < disk.expires);
        core::hint::spin_loop()
    }
}
pub(crate) fn mapping_rollback(f: Function) {
    let disk = super::find(f).unwrap();
    let s = disk.state.lock();
    assert_eq!(s.avail, 0);
    assert_eq!(s.outstanding, 0);
    assert_eq!(
        LIVE[Scenario::MapFailure as usize].load(Ordering::Relaxed),
        3
    );
}
pub(crate) fn returned(f: Function) {
    PEER_RETURNED.store(true, Ordering::Release);
    let flags = arch::disable();
    let disk = super::find(f).unwrap();
    disk.interrupt(disk.vector);
    arch::restore(flags);
}

static WRAP_DONE: AtomicUsize = AtomicUsize::new(0);
pub(crate) fn wrap_done(f: Function) {
    if WRAP_DONE.fetch_add(1, Ordering::AcqRel) == 1 {
        let state = super::find(f).unwrap().state.lock();
        assert_eq!((state.used, state.avail, state.outstanding), (4, 4, 0));
        drop(state);
        crate::log!("M22 real avail and used wrap after 65540 reads PASS\n");
    }
}

//! Controlled production-record populations for the M9d/M9c backing comparison.
use super::*;
use core::sync::atomic::AtomicU64;
static OWNER: AtomicU64 = AtomicU64::new(0);
static LEFT: AtomicU64 = AtomicU64::new(u64::MAX);
fn current_id() -> u64 {
    let p = task::current();
    if p.is_null() {
        0
    } else {
        // SAFETY: execution pins this task across migration.
        unsafe { (*p).id }
    }
}
/// Test-only per-continuation injection includes reservations from nonempty
/// slabs as well as frame refill/payload sites. Other CPUs remain unaffected.
pub(crate) fn fail_after(n: u64) {
    LEFT.store(n, Ordering::Relaxed);
    OWNER.store(
        if n == u64::MAX { 0 } else { current_id() },
        Ordering::Relaxed,
    );
}
pub(crate) fn allocation() -> Result<(), Error> {
    if OWNER.load(Ordering::Relaxed) == 0 || OWNER.load(Ordering::Relaxed) != current_id() {
        return Ok(());
    }
    LEFT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .map(|_| ())
        .map_err(|_| Error::Exhausted)
}
const POPULATION: usize = 32;
fn aligned<T>(value: &Shared<T>) {
    assert_eq!(value.as_ptr() as usize % core::mem::align_of::<T>(), 0);
}
fn packed<const N: usize>(addresses: [usize; N]) {
    assert!(
        addresses
            .iter()
            .enumerate()
            .any(|(i, p)| { addresses[..i].iter().any(|q| p / 4096 == q / 4096) }),
        "small records must share backing pages"
    );
}
pub(crate) fn integration() {
    // SAFETY: current guest driver pins this continuation and its process.
    let t = unsafe { &*task::current() };
    threads::storage_layouts();
    for (name, layout) in [
        ("endpoint", Shared::<Endpoint>::layout()),
        ("directory", Shared::<Directory>::layout()),
        ("entry", Shared::<Entry>::layout()),
        ("slot", core::alloc::Layout::new::<Slot>()),
        ("payload", core::alloc::Layout::new::<Page>()),
    ] {
        crate::log!(
            "M9D_LAYOUT {} size={} align={}\n",
            name,
            layout.size(),
            layout.align()
        );
    }
    let heap_baseline = crate::heap::counts();
    let baseline = memory::free_count();
    let handles: [u64; POPULATION] = core::array::from_fn(|_| {
        let e = Endpoint::extended(2, 1, 2).unwrap();
        aligned(&e);
        let o = Object::ipc(ENDPOINT, Kind::Endpoint(e)).unwrap();
        aligned(&o);
        threads::install_exact(&t.space, o, 7).unwrap()
    });
    packed(handles.map(|h| threads::storage_address(&t.space, h)));
    let objects: [usize; POPULATION] =
        handles.map(|h| threads::lookup(&t.space, h, ENDPOINT, 0).unwrap().as_ptr() as usize);
    packed(objects);
    let endpoint_addresses: [usize; POPULATION] = handles.map(|h| {
        let object = threads::lookup(&t.space, h, ENDPOINT, 0).unwrap();
        endpoint(&object) as *const Endpoint as usize
    });
    packed(endpoint_addresses);
    let slots: [usize; POPULATION] = handles.map(|h| {
        let object = threads::lookup(&t.space, h, ENDPOINT, 0).unwrap();
        let q = endpoint(&object).state.lock();
        assert_eq!(q.head as usize % core::mem::align_of::<Slot>(), 0);
        q.head as usize
    });
    packed(slots);
    let endpoints = baseline - memory::free_count();
    let batches: [Shared<threads::Batch>; POPULATION] = core::array::from_fn(|i| {
        let b = threads::Batch::new().unwrap();
        aligned(&b);
        b.export(&t.space, handles[i], 7, None).unwrap();
        b.export(&t.space, handles[i], 0, None).unwrap();
        b
    });
    packed(core::array::from_fn::<_, POPULATION, _>(|i| {
        batches[i].as_ptr() as usize
    }));
    let prepared = baseline - endpoints - memory::free_count();
    let directories: [Shared<Directory>; POPULATION] = core::array::from_fn(|_| {
        let d = Directory::new().unwrap();
        aligned(&d);
        d
    });
    let entries: [Shared<Entry>; POPULATION] = core::array::from_fn(|i| {
        let e = Shared::new(Entry {
            next: UnsafeCell::new(core::ptr::null_mut()),
            name: Bytes::new(1, false).unwrap(),
            object: threads::lookup(&t.space, handles[i], ENDPOINT, 0).unwrap(),
            rights: 7,
        })
        .unwrap();
        aligned(&e);
        e
    });
    packed(core::array::from_fn::<_, POPULATION, _>(|i| {
        directories[i].as_ptr() as usize
    }));
    packed(core::array::from_fn::<_, POPULATION, _>(|i| {
        entries[i].as_ptr() as usize
    }));
    let names = baseline - endpoints - prepared - memory::free_count();
    drop(entries);
    drop(directories);
    drop(batches);
    for handle in handles {
        threads::close(&t.space, handle).unwrap();
    }
    attachments::drain();
    assert_eq!(memory::free_count(), baseline);
    assert_eq!(crate::heap::counts(), heap_baseline);
    assert!(endpoints < 224 && prepared < 96 && names < 96);
    crate::log!(
        "M9D_TEST populations PASS count={} endpoint-frames={} batch-frames={} name-frames={} alignment=1 exact=1\n",
        POPULATION,
        endpoints,
        prepared,
        names
    );
}

/// Called simultaneously by independent guest continuations. Each owns its
/// scratch mappings and handles; the only shared allocation state is M9a's heap.
pub(crate) fn worker() {
    // SAFETY: current syscall continuation pins this task/process.
    let t = unsafe { &*task::current() };
    // SAFETY: private committed scratch for production synchronization descriptors.
    let base = unsafe { t.space.vm_call(3, 0, 4096, 3).unwrap() };
    for _ in 0..40 {
        let handles: [u64; 24] = core::array::from_fn(|i| {
            if i % 3 == 0 {
                let e = Endpoint::extended(1, 1, 2).unwrap();
                let o = Object::ipc(ENDPOINT, Kind::Endpoint(e)).unwrap();
                return threads::install_exact(&t.space, o, 7).unwrap();
            }
            let words = if i % 3 == 1 {
                [32u64, 1, 0, 0, 0]
            } else {
                [40, 1, 0, 1, 1]
            };
            // SAFETY: initialized fixed-width integer representation, synchronous copy.
            let bytes = unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), 40) };
            t.space.resident().unwrap().write(base, bytes).unwrap();
            let h = threads::syscall(t, if i % 3 == 1 { 9 } else { 14 }, base).unwrap();
            if i % 3 == 1 {
                assert_eq!(threads::syscall(t, 11, h), Ok(0));
                assert_eq!(threads::syscall(t, 12, h), Ok(0));
            } else {
                assert_eq!(threads::syscall(t, 15, h), Ok(0));
                assert_eq!(threads::syscall(t, 16, h), Ok(0));
            }
            h
        });
        let batches: [Shared<threads::Batch>; 24] = core::array::from_fn(|i| {
            let b = threads::Batch::new().unwrap();
            b.export(&t.space, handles[i], 0, None).unwrap();
            b.export(&t.space, handles[(i + 1) % 24], 0, None).unwrap();
            b
        });
        drop(batches);
        for handle in handles {
            threads::close(&t.space, handle).unwrap();
        }
        attachments::drain();
    }
    // SAFETY: no descriptor or reference escapes the completed calls above.
    unsafe {
        t.space.vm_call(4, base, 4096, 0).unwrap();
    }
}

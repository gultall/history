//! Guest assertions and timing hooks. No host-generated jobs or IPC transport.
use super::*;
use crate::memory::Frame;
use core::sync::atomic::{AtomicBool, AtomicU64};
static TARGET: AtomicU64 = AtomicU64::new(0);
static STAGE: AtomicU64 = AtomicU64::new(0);
static REACHED: AtomicBool = AtomicBool::new(false);
static RELEASE: AtomicBool = AtomicBool::new(false);
static PASSED: AtomicBool = AtomicBool::new(false);
static HANDLE: AtomicU64 = AtomicU64::new(0);
static PEER_READY: AtomicBool = AtomicBool::new(false);
static PEER_RELEASE: AtomicBool = AtomicBool::new(false);
static SUCCESSES: AtomicU64 = AtomicU64::new(0);
static PARK_CANCELS: AtomicU64 = AtomicU64::new(0);
static PUBLICATIONS: AtomicU64 = AtomicU64::new(0);
static FIFO_IDS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static REGISTRATIONS: AtomicU64 = AtomicU64::new(0);
static SERVICES: AtomicU64 = AtomicU64::new(0);
static FORBIDDEN: AtomicU64 = AtomicU64::new(0);
static SLEEP_REGISTERED: AtomicBool = AtomicBool::new(false);
// Observation only: called under the sleeping lock's condition, after enqueue.
pub fn sleep_registered(p: *mut Task) {
    // SAFETY: the acquiring continuation and condition pin p.
    if unsafe { (*p).id } == TARGET.load(Ordering::Acquire) {
        SLEEP_REGISTERED.store(true, Ordering::Release);
    }
}
fn wait(mut ready: impl FnMut() -> bool) {
    let limit = arch::by_index(0).ticks.load(Ordering::Relaxed) + 15000;
    while !ready() {
        assert!(
            arch::by_index(0).ticks.load(Ordering::Relaxed) < limit,
            "M8a test deadline stage={}",
            STAGE.load(Ordering::Relaxed)
        );
        core::hint::spin_loop();
    }
}
fn quiesce() {
    wait(crate::qualification::quiescent);
}
pub fn checkpoint(t: &Task, stage: u64) {
    if t.id == TARGET.load(Ordering::Acquire) && stage == STAGE.load(Ordering::Acquire) {
        REACHED.store(true, Ordering::Release);
        wait(|| RELEASE.load(Ordering::Acquire));
    }
}
// Called after dropping the IPC condition, with IF still clear. Self-injection
// also works on one CPU and never waits with interrupts disabled.
pub fn parking(t: &Task) {
    if t.id == TARGET.load(Ordering::Acquire) && STAGE.load(Ordering::Acquire) == 10 {
        assert_eq!(task::test_park_state(t), 1);
        assert_eq!(memory::free_count(), 0);
        t.space.terminate();
        assert_eq!(task::test_park_state(t), 3);
        t.space.terminate(); // repeated cancellation cannot claim another wake
        assert_eq!(task::test_park_state(t), 3);
        PARK_CANCELS.fetch_add(1, Ordering::Release);
    }
}
pub fn publication(t: &Task) {
    if t.id == TARGET.load(Ordering::Acquire) && matches!(STAGE.load(Ordering::Acquire), 9 | 10) {
        assert_eq!(PUBLICATIONS.fetch_add(1, Ordering::AcqRel), 0);
    }
}
fn fifo_event(t: &Task, count: &AtomicU64) {
    if FIFO_IDS.iter().any(|id| id.load(Ordering::Acquire) == t.id) {
        let index = count.fetch_add(1, Ordering::Relaxed) as usize;
        assert!(index < 2);
        assert_eq!(t.id, FIFO_IDS[index].load(Ordering::Acquire));
    }
}
pub fn registered(t: &Task) {
    fifo_event(t, &REGISTRATIONS);
}
pub fn served(t: &Task) {
    fifo_event(t, &SERVICES);
}
pub fn hook(owner: &Task, t: &mut task::Trap) {
    match t.rax {
        0x143 => checkpoint(owner, 8),
        0x144 => assert_eq!(memory::free_count(), 0),
        0x145 => {
            PEER_READY.store(true, Ordering::Release);
            wait(|| PEER_RELEASE.load(Ordering::Acquire));
        }
        0x140 => {
            SUCCESSES.fetch_add(1, Ordering::Relaxed);
            PASSED.store(true, Ordering::Release);
        }
        0x141 => HANDLE.store(t.rdi, Ordering::Release),
        0x142 => {
            FORBIDDEN.fetch_add(1, Ordering::Release);
        }
        _ => unreachable!(),
    }
    t.rax = 0;
}
struct Pressure(u64);
impl Pressure {
    fn new() -> Self {
        let mut p = Self(0);
        while let Ok(f) = Frame::alloc() {
            // SAFETY: private pressure list owns the frame.
            unsafe {
                f.test_store(p.0);
            }
            p.0 = f.into_raw();
        }
        assert_eq!(memory::free_count(), 0);
        p
    }
}
impl Drop for Pressure {
    fn drop(&mut self) {
        while self.0 != 0 {
            // SAFETY: each linked frame is exclusively retained by this owner.
            unsafe {
                let f = Frame::from_raw(self.0);
                self.0 = f.test_load();
                drop(f);
            }
        }
    }
}
fn object(slots: u64, maximum: u64) -> Result<Shared<Object>, i64> {
    Object::ipc(
        ENDPOINT,
        Kind::Endpoint(Endpoint::extended(slots, maximum, 0)?),
    )
    .map_err(errno)
}
fn write(t: &Task, base: u64, bytes: &[u8]) {
    t.space.resident().unwrap().write(base, bytes).unwrap();
}
fn call(t: &Task, base: u64, number: u64, words: &[u64]) -> Result<u64, i64> {
    // SAFETY: plain native LE integer layout; slice is live until synchronous copy.
    write(t, base, unsafe {
        core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 8)
    });
    syscall(t, number, base)
}

#[inline(never)] // Keep scratch and the rest of IPC qualification on separate frames.
fn payload_backing(t: &Task) {
    const POPULATION: u64 = 128;
    let frames = memory::free_count();
    let heap = crate::heap::counts();
    // SAFETY: the driver owns this committed descriptor and two disjoint buffers.
    let base = unsafe { t.space.vm_call(3, 0, 5 * 4096, 3).unwrap() };
    let source = base + 4096;
    let destination = base + 3 * 4096;
    let baseline = memory::free_count();
    let create = |slots, maximum| call(t, base, 17, &[40, 1, 0, slots, maximum]);
    let small = create(POPULATION, 1).unwrap();
    let small_frames = baseline - memory::free_count();
    let before_staging = memory::free_count();
    write(t, source, &[0x5a]);
    // Retain concurrently live instances of the production send staging path
    // to measure its backing independently from shared queue administration.
    let mut staging = [const { None }; 32];
    for item in &mut staging {
        *item = Some(Bytes::source(t, source, 1, false).unwrap());
    }
    let staging_frames = before_staging - memory::free_count();
    assert!(staging_frames <= 1);
    drop(staging);
    assert_eq!(memory::free_count(), before_staging);
    let pressure = Pressure::new();
    // The queue's one-byte slots pin a slab that still has available entries.
    assert_eq!(call(t, base, 21, &[48, 1, 0, small, source, 1]), Ok(1));
    assert_eq!(call(t, base, 22, &[48, 1, 0, small, destination, 1]), Ok(1));
    assert_eq!(threads::close(&t.space, small), Ok(0));
    drop(pressure);
    assert_eq!(memory::free_count(), baseline);
    let paged = create(POPULATION, (PAGE_BYTES + 1) as u64).unwrap();
    let paged_frames = baseline - memory::free_count();
    assert!(paged_frames - small_frames >= 2 * POPULATION - 2);
    threads::close(&t.space, paged).unwrap();

    let data: [u8; 251] = core::array::from_fn(|i| i as u8);
    let maximum = 5000;
    for offset in (0..maximum).step_by(data.len()) {
        write(t, source + offset as u64, &data);
    }
    for n in [
        0,
        1,
        15,
        16,
        17,
        31,
        32,
        33,
        63,
        64,
        65,
        127,
        128,
        129,
        255,
        256,
        257,
        511,
        512,
        513,
        1023,
        1024,
        1025,
        CHUNK - 1,
        CHUNK,
        CHUNK + 1,
        PAGE_BYTES - 1,
        PAGE_BYTES,
        PAGE_BYTES + 1,
        maximum,
    ] {
        for maximum in [n.max(1), maximum] {
            let h = create(2, maximum as u64).unwrap();
            assert_eq!(
                call(t, base, 21, &[48, 1, 0, h, source, n as u64]),
                Ok(n as u64)
            );
            assert_eq!(
                call(t, base, 22, &[48, 1, 0, h, destination, maximum as u64]),
                Ok(n as u64)
            );
            let mut actual = [0; 251];
            for offset in (0..n).step_by(data.len()) {
                let count = (n - offset).min(data.len());
                // SAFETY: private committed destination, initialized by receive.
                unsafe {
                    t.space
                        .copy_user(destination + offset as u64, &mut actual[..count])
                        .unwrap()
                };
                assert_eq!(actual[..count], data[..count]);
            }
            threads::close(&t.space, h).unwrap();
        }
    }
    let h = create(2, 1).unwrap();
    let small_baseline = memory::free_count();
    let small_heap = crate::heap::counts();
    storage_tests::fail_after(0);
    assert_eq!(call(t, base, 21, &[48, 1, 0, h, source, 1]), Err(-12));
    storage_tests::fail_after(u64::MAX);
    assert_eq!(memory::free_count(), small_baseline);
    assert_eq!(crate::heap::counts(), small_heap);
    assert_eq!(call(t, base, 21, &[48, 1, 0, h, source, 1]), Ok(1));
    assert_eq!(call(t, base, 22, &[48, 1, 0, h, destination, 1]), Ok(1));
    threads::close(&t.space, h).unwrap();
    // SAFETY: all descriptors, buffers and endpoint operations are quiescent.
    unsafe { t.space.vm_call(4, base, 5 * 4096, 0).unwrap() };
    assert_eq!(memory::free_count(), frames);
    assert_eq!(crate::heap::counts(), heap);
    crate::log!(
        "M17 IPC payload PASS slots={} small-frames={} paged-frames={} staging-frames={} boundaries=1 zero-free=1 exact=1\n",
        POPULATION,
        small_frames,
        paged_frames,
        staging_frames
    );
}

#[inline(never)]
fn handle_population(t: &Task) {
    const COUNT: u64 = 512;
    let frames = memory::free_count();
    let heap = crate::heap::counts();
    // SAFETY: the driver alone owns the committed descriptor, attachment and result pages.
    let base = unsafe { t.space.vm_call(3, 0, 4 * 4096, 3).unwrap() };
    let input = base + 4096;
    let output = base + 3 * 4096;
    let receiver = call(t, base, 24, &[48, 1, 0, 1, 1, COUNT]).unwrap();
    let source = call(t, base, 17, &[40, 1, 0, 1, 1]).unwrap();
    let object = threads::lookup(&t.space, source, ENDPOINT, 1).unwrap();
    let first = threads::install_exact(&t.space, object.clone(), 1).unwrap();
    for i in 1..COUNT {
        assert_eq!(
            threads::install_exact(&t.space, object.clone(), 1),
            Ok(first + i)
        );
    }
    assert!(threads::check_handle_index(&t.space) <= 12);
    for i in 0..COUNT {
        let at = input + i * 16;
        write(t, at, &(first + i).to_le_bytes());
        write(t, at + 8, &1u64.to_le_bytes());
    }
    assert_eq!(
        call(t, base, 25, &[64, 1, 0, receiver, 0, 0, input, COUNT]),
        Ok(0)
    );
    let pressure = Pressure::new();
    assert_eq!(
        call(
            t,
            base,
            26,
            &[72, 1, 0, receiver, 0, 0, output, COUNT, base + 128]
        ),
        Ok(0)
    );
    assert_eq!(memory::free_count(), 0);
    let height = threads::check_handle_index(&t.space);
    assert!(height <= 15);
    let mut bytes = [0; 8];
    // SAFETY: the driver owns the initialized receive output and private scratch.
    unsafe { t.space.copy_user(output, &mut bytes).unwrap() };
    let received = u64::from_le_bytes(bytes);
    for i in 0..COUNT {
        let step = (i * 173) % COUNT;
        let id = received + step;
        // SAFETY: this address names an initialized handle result in the driver's mapping.
        unsafe { t.space.copy_user(output + step * 8, &mut bytes).unwrap() };
        assert_eq!(u64::from_le_bytes(bytes), id);
        assert_eq!(
            threads::lookup(&t.space, id, ENDPOINT, 1).unwrap().as_ptr(),
            object.as_ptr()
        );
        assert!(matches!(
            threads::lookup(&t.space, id, ENDPOINT, 2),
            Err(-13)
        ));
        assert_eq!(threads::close(&t.space, first + step), Ok(0));
        assert_eq!(threads::close(&t.space, id), Ok(0));
        assert_eq!(threads::close(&t.space, id), Err(-9));
    }
    drop(pressure);
    let replacement = threads::install_exact(&t.space, object.clone(), 1).unwrap();
    assert!(replacement >= received + COUNT);
    threads::close(&t.space, replacement).unwrap();
    threads::close(&t.space, source).unwrap();
    threads::close(&t.space, receiver).unwrap();
    drop(object);
    attachments::drain();
    // SAFETY: all buffers and descriptors are quiescent.
    unsafe { t.space.vm_call(4, base, 4 * 4096, 0).unwrap() };
    assert_eq!(memory::free_count(), frames);
    assert_eq!(crate::heap::counts(), heap);
    crate::log!(
        "M17 handle index PASS ordinary={} attached={} height={} zero-free=1 exact=1\n",
        COUNT,
        COUNT,
        height
    );
}
fn publish(t: &Task, base: u64, dir: u64, h: u64, rights: u64) -> u64 {
    write(t, base + 128, b"copy");
    call(t, base, 18, &[64, 1, 0, dir, base + 128, 4, h, rights]).unwrap()
}
fn remove(t: &Task, binding: u64) {
    assert_eq!(syscall(t, 20, binding), Ok(0));
    threads::close(&t.space, binding).unwrap();
}
// Recovery by name first acquires a publication-aware handle via the real open
// syscall. Only that fallible acquisition copies a name; unlink itself does not.
fn remove_name(t: &Task, base: u64, dir: u64, name: u64, len: u64) {
    let binding = call(t, base, 19, &[64, 1, 2, dir, name, len, 4, 0]).unwrap();
    remove(t, binding);
}
fn spawn(
    image: &[u8],
    dir: &Shared<Object>,
    argument: u64,
    rights: u64,
) -> (*mut Task, Shared<Process>) {
    let p = task::construct(image, b'8').unwrap();
    // SAFETY: test owns unpublished task; explicit grant precedes publication.
    unsafe {
        let h = threads::install_exact(&(*p).space, dir.clone(), rights).unwrap();
        (*p).startup_record(0, h, argument);
        let process = (*p).space.clone();
        (p, process)
    }
}
fn run(p: *mut Task) {
    // SAFETY: transfers the sole runnable ownership of an unpublished task.
    unsafe {
        task::publish(p, 0);
    }
}
pub fn integration() {
    quiesce();
    // SAFETY: driver owns its continuation throughout qualification.
    let t = unsafe { &*task::current() };
    payload_backing(t);
    handle_population(t);
    let initial = memory::free_count();
    let initial_heap = crate::heap::counts();
    // SAFETY: current process pinned; VM operation uses its sleeping guard.
    let base = unsafe { t.space.vm_call(3, 0, 4 * 4096, 3).unwrap() };
    let baseline = memory::free_count();
    // Every allocation in queue backing, object storage and handle publication.
    let mut sites = 0;
    loop {
        let heap_before_failure = crate::heap::counts();
        storage_tests::fail_after(sites);
        let result = object(2, 5000).and_then(|o| threads::install_exact(&t.space, o, 7));
        storage_tests::fail_after(u64::MAX);
        match result {
            Ok(h) => {
                threads::close(&t.space, h).unwrap();
                break;
            }
            Err(e) => assert_eq!(e, -12),
        }
        assert_eq!(memory::free_count(), baseline);
        assert_eq!(crate::heap::counts(), heap_before_failure);
        sites += 1;
    }
    assert_eq!(memory::free_count(), baseline);
    let dir = Object::ipc(DIRECTORY, Kind::Directory(Directory::new().unwrap())).unwrap();
    let dh = threads::install_exact(&t.space, dir.clone(), 3).unwrap();
    let directory_baseline = memory::free_count();
    let o = object(2, 8192).unwrap();
    let e = endpoint(&o);
    let h = threads::install_exact(&t.space, o.clone(), 7).unwrap();
    let before_publish = memory::free_count();
    write(t, base + 128, b"copy");
    let mut name_sites = 0;
    let publication = loop {
        let heap_before_failure = crate::heap::counts();
        storage_tests::fail_after(name_sites);
        let result = call(t, base, 18, &[64, 1, 0, dh, base + 128, 4, h, 7]);
        storage_tests::fail_after(u64::MAX);
        if let Ok(binding) = result {
            break binding;
        }
        assert_eq!(result, Err(-12));
        assert_eq!(memory::free_count(), before_publish);
        assert_eq!(crate::heap::counts(), heap_before_failure);
        name_sites += 1;
    };
    let before_open = memory::free_count();
    for site in [0, 1] {
        let heap_before_failure = crate::heap::counts();
        storage_tests::fail_after(site);
        assert_eq!(
            call(t, base, 19, &[64, 1, 0, dh, base + 128, 4, 4, 2]),
            Err(-12)
        );
        storage_tests::fail_after(u64::MAX);
        assert!(!e.closed());
        assert_eq!(e.receivers(), 1);
        assert_eq!(memory::free_count(), before_open);
        assert_eq!(crate::heap::counts(), heap_before_failure);
    }
    // Multi-page names compare outside conditions and have no fixed cap.
    for i in 0..25 {
        write(t, base + 4096 + i * 200, &[b'x'; 200]);
    }
    let long_binding = call(t, base, 18, &[64, 1, 0, dh, base + 4096, 5000, h, 1]).unwrap();
    let long = call(t, base, 19, &[64, 1, 0, dh, base + 4096, 5000, 4, 1]).unwrap();
    threads::close(&t.space, long).unwrap();
    let revision = directory(&dir).state.lock().revision;
    directory(&dir).state.lock().revision = u64::MAX;
    remove(t, long_binding); // unlink succeeds even when insertion identity is exhausted
    assert_eq!(
        call(t, base, 19, &[64, 1, 0, dh, base + 4096, 5000, 4, 0]),
        Err(-2)
    );
    directory(&dir).state.lock().revision = revision;
    assert_eq!(memory::free_count(), before_open);
    // Read-only destinations and untouched demand pages cannot consume a record.
    write(t, base + 4096, &[7; 32]);
    assert_eq!(send(t, e, base + 4096, 32), Ok(32));
    assert_eq!(receive(t, e, task::CODE, 8192), Err(-14));
    // SAFETY: ordinary demand reservation through production VM API.
    let demand = unsafe { t.space.vm_call(5, 0, 8192, 3).unwrap() };
    let before = memory::free_count();
    assert_eq!(receive(t, e, demand, 8192), Err(-14));
    assert_eq!(memory::free_count(), before);
    assert_eq!(e.state.lock().count, 1);
    // Production dispatch: only the last zero byte of a boundary descriptor is
    // absent. A populating copy used to allocate and consume the queued record.
    // SAFETY: reserve private pages, then populate only the first via copy_user.
    let descriptors = unsafe { t.space.vm_call(5, 0, 8192, 3).unwrap() };
    let mut byte = [0];
    // SAFETY: driver owns this space and the private one-byte destination.
    unsafe { t.space.copy_user(descriptors, &mut byte).unwrap() };
    let address = descriptors + 4096 - 47;
    let words = [48u64, 1, 0, h, base + 4096, 8192];
    // SAFETY: initialized integer representation, descriptor's final byte is zero.
    let bytes = unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), 48) };
    write(t, address, &bytes[..47]);
    let before_descriptor = memory::free_count();
    assert_eq!(syscall(t, 22, address), Err(-14));
    assert_eq!(memory::free_count(), before_descriptor);
    assert_eq!(e.state.lock().count, 1);
    let pressure = Pressure::new();
    assert_eq!(syscall(t, 22, address), Err(-14));
    assert_eq!(e.state.lock().count, 1);
    assert_eq!(call(t, base, 22, &words), Ok(32));
    assert_eq!(memory::free_count(), 0);
    assert_eq!(e.state.lock().count, 0);
    drop(pressure);
    // Existing input-copy semantics still populate for other operations.
    // SAFETY: private reservation; population supplies the zero final byte.
    unsafe { t.space.copy_user(descriptors + 4096, &mut byte).unwrap() };
    assert_eq!(send(t, e, base + 4096, 32), Ok(32));
    assert_eq!(syscall(t, 22, address), Ok(32));
    assert_eq!(send(t, e, base + 4096, 32), Ok(32));
    // SAFETY: complete private descriptor reservation no longer in use.
    unsafe { t.space.vm_call(4, descriptors, 8192, 0).unwrap() };
    for site in [0, 1, 2] {
        let heap_before_failure = crate::heap::counts();
        storage_tests::fail_after(site);
        assert_eq!(send(t, e, base + 4096, 8192), Err(-12));
        storage_tests::fail_after(u64::MAX);
        assert_eq!(memory::free_count(), before);
        assert_eq!(crate::heap::counts(), heap_before_failure);
        assert_eq!(e.state.lock().count, 1);
        assert!(!e.state.lock().producing);
    }
    // Zero-free-frame receive and shutdown, resident copy and exact reclamation.
    let pressure = Pressure::new();
    assert_eq!(receive(t, e, base + 4096, 8192), Ok(32));
    assert_eq!(memory::free_count(), 0);
    assert_eq!(send(t, e, base + 4096, 8192), Err(-12));
    e.shutdown();
    assert_eq!(syscall(t, 20, publication), Ok(0));
    assert_eq!(memory::free_count(), 0);
    assert_eq!(syscall(t, 20, publication), Err(-2));
    drop(pressure);
    // SAFETY: driver owns complete dynamic demand interval.
    unsafe {
        t.space.vm_call(4, demand, 8192, 0).unwrap();
    }
    let same_object_replacement = publish(t, base, dh, h, 7);
    assert_eq!(syscall(t, 20, publication), Err(-2));
    remove(t, same_object_replacement);
    threads::close(&t.space, publication).unwrap();
    assert_eq!(syscall(t, 20, publication), Err(-9));
    assert_eq!(syscall(t, 20, dh), Err(-9));
    threads::close(&t.space, h).unwrap();
    drop(o);
    crate::log!(
        "M8A_TEST allocation PASS constructor-sites={} name-sites={} rollback=1 resident-receive=1 demand-retry=1 zero-free=1\n",
        sites,
        name_sites
    );

    // Focused lock-order detector probe: reject the forbidden edge before taking
    // a VM lock. Production checks use the identical predicate at every entry.
    {
        let _q = directory(&dir).state.lock();
        assert!(!vm_order_valid());
    }
    assert_vm_order();
    assert_eq!(t.vm_owned.load(Ordering::Relaxed), 0);

    let published = object(1, 8192).unwrap();
    let ph = threads::install_exact(&t.space, published.clone(), 7).unwrap();
    let publication = publish(t, base, dh, ph, 7);
    PASSED.store(false, Ordering::Release);
    let (p, process) = spawn(b"/tests/ipc_tests".as_slice(), &dir, 0, 3);
    run(p);
    quiesce();
    assert!(PASSED.load(Ordering::Acquire));
    drop(process);
    crate::task::drain_retirement();
    write(t, base + 128, b"left");
    assert_eq!(
        call(t, base, 19, &[64, 1, 0, dh, base + 128, 4, 4, 2]),
        Err(-13)
    );
    let send_handle = call(t, base, 19, &[64, 1, 0, dh, base + 128, 4, 4, 1]).unwrap();
    assert_eq!(
        call(t, base, 21, &[48, 1, 0, send_handle, base + 4096, 32]),
        Ok(32)
    );
    assert_eq!(receive(t, endpoint(&published), base + 4096, 8192), Ok(32));
    threads::close(&t.space, send_handle).unwrap();
    remove_name(t, base, dh, base + 128, 4);
    write(t, base + 128, b"copy");
    remove(t, publication);
    threads::close(&t.space, ph).unwrap();
    drop(published);
    assert_eq!(memory::free_count(), directory_baseline); // retained directory owners
    crate::log!(
        "M8A_TEST abi PASS flags=1 names=1 rights=1 full=1 copy-retry=1 last-receive=1 shutdown-drain=1\n"
    );

    // A real Rust caller acquires unlink authority before memory pressure. Its
    // syscall uses only the bound handle, including after closing its directory.
    PASSED.store(false, Ordering::Release);
    let (p, process) = spawn(b"/tests/binding_rust".as_slice(), &dir, 0, 3);
    // SAFETY: unpublished task exclusively owned until run().
    TARGET.store(unsafe { (*p).id }, Ordering::Release);
    STAGE.store(8, Ordering::Release);
    REACHED.store(false, Ordering::Release);
    RELEASE.store(false, Ordering::Release);
    run(p);
    wait(|| REACHED.load(Ordering::Acquire));
    let pressure = Pressure::new();
    RELEASE.store(true, Ordering::Release);
    quiesce();
    assert!(PASSED.load(Ordering::Acquire));
    drop(process);
    crate::task::drain_retirement();
    drop(pressure);
    STAGE.store(0, Ordering::Release);
    TARGET.store(0, Ordering::Release);
    assert_eq!(memory::free_count(), directory_baseline);
    crate::log!(
        "M8A_TEST binding PASS handle-only=1 zero-free=1 rust=1 authority=1 replacement=1 aliases=1
"
    );
    // Real C wrapper receives a split resident descriptor and rejects its
    // nonresident twin at zero frames, preserving the record for the retry.
    {
        let o = object(1, 8192).unwrap();
        let h = threads::install_exact(&t.space, o.clone(), 7).unwrap();
        let binding = publish(t, base, dh, h, 7);
        assert_eq!(send(t, endpoint(&o), base + 4096, 32), Ok(32));
        let (p, process) = spawn(b"/tests/ipc_probe".as_slice(), &dir, 9, 1);
        // SAFETY: unpublished task is exclusively owned until run().
        TARGET.store(unsafe { (*p).id }, Ordering::Release);
        STAGE.store(8, Ordering::Release);
        REACHED.store(false, Ordering::Release);
        RELEASE.store(false, Ordering::Release);
        PASSED.store(false, Ordering::Release);
        run(p);
        wait(|| REACHED.load(Ordering::Acquire));
        let pressure = Pressure::new();
        RELEASE.store(true, Ordering::Release);
        quiesce();
        assert!(PASSED.load(Ordering::Acquire));
        assert_eq!(endpoint(&o).state.lock().count, 0);
        drop(process);
        crate::task::drain_retirement();
        drop(pressure);
        remove(t, binding);
        threads::close(&t.space, h).unwrap();
        drop(o);
        assert_eq!(memory::free_count(), directory_baseline);
        STAGE.store(0, Ordering::Release);
        TARGET.store(0, Ordering::Release);
        crate::log!(
            "M8A_TEST descriptor PASS boundary=1 absent=1 zero-free=1 preserved=1 c=1 rust=1\n"
        );
    }
    // Pin the exact immutable grant before unlink/restart. An old pin neither
    // redirects to the replacement nor resurrects receive authority after close.
    for mode in [6, 7, 8] {
        let old = object(1, 8192).unwrap();
        let oldh = threads::install_exact(&t.space, old.clone(), 7).unwrap();
        let old_binding = publish(t, base, dh, oldh, 7);
        let (p, process) = spawn(
            b"/tests/ipc_probe".as_slice(),
            &dir,
            mode,
            if mode == 8 { 3 } else { 1 },
        );
        // SAFETY: unpublished task remains exclusively owned before run().
        TARGET.store(unsafe { (*p).id }, Ordering::Release);
        STAGE.store(5, Ordering::Release);
        REACHED.store(false, Ordering::Release);
        RELEASE.store(false, Ordering::Release);
        PASSED.store(false, Ordering::Release);
        HANDLE.store(0, Ordering::Release);
        run(p);
        wait(|| REACHED.load(Ordering::Acquire));
        remove(t, old_binding);
        let fresh = object(1, 8192).unwrap();
        let freshh = threads::install_exact(&t.space, fresh.clone(), 7).unwrap();
        let fresh_binding = publish(t, base, dh, freshh, 7);
        if mode == 7 {
            threads::close(&t.space, oldh).unwrap();
        }
        STAGE.store(0, Ordering::Release);
        RELEASE.store(true, Ordering::Release);
        if mode == 6 || mode == 8 {
            wait(|| HANDLE.load(Ordering::Acquire) > 0);
            let opened =
                threads::lookup(&process, HANDLE.load(Ordering::Acquire), ENDPOINT, 7).unwrap();
            assert_eq!(opened.as_ptr(), old.as_ptr());
            drop(opened);
            assert_eq!(send(t, endpoint(&old), base + 4096, 32), Ok(32));
        }
        quiesce();
        assert!(PASSED.load(Ordering::Acquire));
        drop(process);
        crate::task::drain_retirement();
        if mode == 6 || mode == 8 {
            threads::close(&t.space, oldh).unwrap();
        }
        assert_eq!(endpoint(&fresh).state.lock().count, 0);
        remove(t, fresh_binding);
        threads::close(&t.space, freshh).unwrap();
        drop(old);
        drop(fresh);
        assert_eq!(memory::free_count(), directory_baseline);
    }
    // Force producer/consumer reservations across preemption, migration,
    // shutdown and cancellation. The resumed kernel call must unwind normally.
    for (slots, stage) in [
        (1, 1),
        (1, 2),
        (1, 3),
        (2, 1),
        (2, 2),
        (2, 3),
        (2, 6),
        (2, 7),
    ] {
        let producer = stage == 1 || stage == 6;
        let consumer = stage == 2 || stage == 7;
        let o = object(slots, 8192).unwrap();
        let h = threads::install_exact(&t.space, o.clone(), 7).unwrap();
        let e = endpoint(&o);
        let binding = publish(t, base, dh, h, 7);
        write(t, base + 4096, &[9; 32]);
        if !producer || slots > 1 {
            let len = if stage == 7 { 8192 } else { 32 };
            assert_eq!(send(t, e, base + 4096, len), Ok(len));
        }
        let (p, process) = spawn(
            b"/tests/ipc_probe".as_slice(),
            &dir,
            if producer { 2 } else { 3 },
            1,
        );
        // SAFETY: unpublished task is exclusively owned before runnable transfer.
        TARGET.store(unsafe { (*p).id }, Ordering::Release);
        STAGE.store(stage, Ordering::Release);
        REACHED.store(false, Ordering::Release);
        RELEASE.store(false, Ordering::Release);
        HANDLE.store(0, Ordering::Release);
        // Disk-backed executable acquisition can resume the driver on any
        // CPU. Both contenders start on CPU0 so the driver can observe the
        // paused continuation independently after migrating it.
        crate::qualification::migrate(0);
        run(p);
        wait(|| REACHED.load(Ordering::Acquire));
        // SAFETY: paused continuation and process observer pin its Task.
        let vm_depth = unsafe { (*p).vm_owned.load(Ordering::Relaxed) };
        assert_eq!(vm_depth, if consumer { 1 } else { 0 });
        {
            let q = e.state.lock();
            assert_eq!(q.producing, producer);
            assert_eq!(q.consuming, consumer);
        }
        if producer && slots > 1 {
            assert_eq!(receive(t, e, base + 4096, 8192), Ok(32));
            assert_eq!(e.state.lock().count, 0);
        }
        if producer || (consumer && slots == 1) {
            assert_eq!(send(t, e, base + 4096, 32), Err(-11));
        } else if consumer {
            assert_eq!(send(t, e, base + 4096, 32), Ok(32));
        }
        if arch::CPU_COUNT.load(Ordering::Acquire) > 1 {
            let destination = arch::CPU_COUNT.load(Ordering::Acquire) - 1;
            // SAFETY: paused kernel continuation and process pin preserve Task.
            unsafe {
                (*p).target.store(destination, Ordering::Release);
            }
            wait(|| {
                let flags = arch::disable();
                let active = arch::by_index(destination as usize)
                    .current
                    .load(Ordering::Acquire)
                    == p;
                arch::restore(flags);
                active
            });
        }
        process.terminate();
        e.shutdown();
        let child_handle = HANDLE.load(Ordering::Acquire);
        assert!(child_handle > 0);
        threads::close(&process, child_handle).unwrap();
        threads::close(&t.space, h).unwrap(); // all installed RECEIVE grants gone
        assert_eq!(e.receivers(), 0);
        let pressure = Pressure::new();
        assert_eq!(syscall(t, 20, binding), Ok(0));
        assert_eq!(memory::free_count(), 0);
        RELEASE.store(true, Ordering::Release);
        quiesce();
        assert_eq!(FORBIDDEN.load(Ordering::Acquire), 0);
        {
            let q = e.state.lock();
            assert!(!q.producing && !q.consuming);
            assert_eq!(q.count, if consumer { slots } else { 0 });
        }
        drop(process);
        crate::task::drain_retirement();
        drop(pressure);
        threads::close(&t.space, binding).unwrap();
        drop(o);
        assert_eq!(memory::free_count(), directory_baseline);
        crate::log!(
            "M8A_TEST reservation PASS slots={} stage={} shutdown=1 cancellation=1 zero-free=1\n",
            slots,
            stage
        );
    }
    // Contending for destination VM ownership must precede head reservation.
    {
        let o = object(1, 8192).unwrap();
        let h = threads::install_exact(&t.space, o.clone(), 7).unwrap();
        let binding = publish(t, base, dh, h, 7);
        let e = endpoint(&o);
        assert_eq!(send(t, e, base + 4096, 32), Ok(32));
        let (p, process) = spawn(b"/tests/ipc_probe".as_slice(), &dir, 3, 1);
        // SAFETY: exclusive unpublished continuation before run().
        TARGET.store(unsafe { (*p).id }, Ordering::Release);
        STAGE.store(4, Ordering::Release);
        REACHED.store(false, Ordering::Release);
        RELEASE.store(false, Ordering::Release);
        run(p);
        wait(|| REACHED.load(Ordering::Acquire));
        let vm = process.resident().unwrap();
        let waits = crate::threads::tests::VM_WAITS.load(Ordering::Relaxed);
        STAGE.store(0, Ordering::Release);
        RELEASE.store(true, Ordering::Release);
        wait(|| crate::threads::tests::VM_WAITS.load(Ordering::Relaxed) > waits);
        assert!(!e.state.lock().consuming);
        process.terminate();
        drop(vm);
        quiesce();
        drop(process);
        crate::task::drain_retirement();
        assert_eq!(e.state.lock().count, 1);
        assert_eq!(FORBIDDEN.load(Ordering::Acquire), 0);
        remove(t, binding);
        threads::close(&t.space, h).unwrap();
        drop(o);
        assert_eq!(memory::free_count(), directory_baseline);
    }
    STAGE.store(0, Ordering::Release);
    TARGET.store(0, Ordering::Release);
    nested_waits(t, base, &dir, dh);
    // Register two independent receivers in a known order, then hold the first
    // reservation while the second record is available. Service order is recorded
    // at reservation, independently of userspace completion/scheduling order.
    {
        let o = object(2, 8192).unwrap();
        let h = threads::install_exact(&t.space, o.clone(), 7).unwrap();
        let binding = publish(t, base, dh, h, 7);
        let (first, first_process) = spawn(b"/tests/ipc_probe".as_slice(), &dir, 11, 1);
        let (second, second_process) = spawn(b"/tests/ipc_probe".as_slice(), &dir, 12, 1);
        // SAFETY: both continuations are unpublished and exclusively owned.
        unsafe {
            FIFO_IDS[0].store((*first).id, Ordering::Release);
            FIFO_IDS[1].store((*second).id, Ordering::Release);
            TARGET.store((*first).id, Ordering::Release);
        }
        REGISTRATIONS.store(0, Ordering::Release);
        SERVICES.store(0, Ordering::Release);
        let successes = SUCCESSES.load(Ordering::Acquire);
        STAGE.store(2, Ordering::Release);
        REACHED.store(false, Ordering::Release);
        RELEASE.store(false, Ordering::Release);
        run(first);
        wait(|| REGISTRATIONS.load(Ordering::Acquire) == 1);
        run(second);
        wait(|| REGISTRATIONS.load(Ordering::Acquire) == 2);
        {
            let q = endpoint(&o).state.lock();
            assert_eq!(q.wait.front(), first);
            // SAFETY: queue lock pins both links; registration order was observed.
            assert_eq!(unsafe { (*first).wait.next.get().read() }, second);
        }
        write(t, base + 4096, &1u64.to_le_bytes());
        assert_eq!(send(t, endpoint(&o), base + 4096, 8), Ok(8));
        wait(|| REACHED.load(Ordering::Acquire));
        write(t, base + 4096, &2u64.to_le_bytes());
        assert_eq!(send(t, endpoint(&o), base + 4096, 8), Ok(8));
        assert_eq!(SERVICES.load(Ordering::Acquire), 1);
        assert_eq!(endpoint(&o).state.lock().wait.front(), second);
        RELEASE.store(true, Ordering::Release);
        quiesce();
        assert_eq!(SERVICES.load(Ordering::Acquire), 2);
        assert_eq!(SUCCESSES.load(Ordering::Acquire), successes + 2);
        assert!(endpoint(&o).state.lock().wait.front().is_null());
        for id in &FIFO_IDS {
            id.store(0, Ordering::Release);
        }
        drop(first_process);
        drop(second_process);
        task::drain_retirement();
        remove(t, binding);
        threads::close(&t.space, h).unwrap();
        drop(o);
        assert_eq!(memory::free_count(), directory_baseline);
        STAGE.store(0, Ordering::Release);
        TARGET.store(0, Ordering::Release);
        crate::log!("M8A_TEST receiver-fifo PASS registered=2 served=2 exact=1\n");
    }
    // Last receiver dies with its own handles intact. The surviving ring-3 sender
    // owns only SEND and sees EPIPE, then completes unrelated queue work. It also
    // tries the driver's numeric handle without installing that object locally.
    {
        let o = object(1, 8192).unwrap();
        let h = threads::install_exact(&t.space, o.clone(), 7).unwrap();
        let binding = publish(t, base, dh, h, 7);
        let (receiver, process) = spawn(b"/tests/ipc_probe".as_slice(), &dir, 10, 1);
        let (sender, sender_process) =
            spawn(b"/tests/ipc_probe".as_slice(), &dir, 14 | (h << 8), 1);
        assert_eq!(
            threads::lookup(&sender_process, h, ENDPOINT, 1).err(),
            Some(-9)
        );
        // SAFETY: exclusive unpublished receiver until run().
        TARGET.store(unsafe { (*receiver).id }, Ordering::Release);
        STAGE.store(8, Ordering::Release);
        REACHED.store(false, Ordering::Release);
        RELEASE.store(false, Ordering::Release);
        PEER_READY.store(false, Ordering::Release);
        PEER_RELEASE.store(false, Ordering::Release);
        let successes = SUCCESSES.load(Ordering::Acquire);
        run(receiver);
        wait(|| REACHED.load(Ordering::Acquire));
        run(sender);
        wait(|| PEER_READY.load(Ordering::Acquire));
        threads::close(&t.space, h).unwrap(); // driver relinquishes its own grant
        assert_eq!(endpoint(&o).receivers(), 1);
        process.terminate();
        drop(process); // observer must not retain the dead process's handle table
        RELEASE.store(true, Ordering::Release);
        wait(|| {
            task::LIVE.load(Ordering::Acquire) == 2
                && task::REAP_PENDING.load(Ordering::Acquire) == 0
        });
        assert_eq!(endpoint(&o).receivers(), 0);
        assert!(endpoint(&o).closed());
        PEER_RELEASE.store(true, Ordering::Release);
        quiesce();
        assert_eq!(SUCCESSES.load(Ordering::Acquire), successes + 1);
        assert_eq!(FORBIDDEN.load(Ordering::Acquire), 0);
        drop(sender_process);
        task::drain_retirement();
        remove(t, binding);
        drop(o);
        assert_eq!(memory::free_count(), directory_baseline);
        STAGE.store(0, Ordering::Release);
        TARGET.store(0, Ordering::Release);
        crate::log!(
            "M8A_TEST peer-death PASS last-receiver=1 sender-epipe=1 unrelated=1 foreign-handle=1\n"
        );
    }
    // Force cancellation before IPC registration and in intrinsic Parking for
    // both queues. The latter hook observes 1 -> 3 before the scheduling trap;
    // exactly one runnable publication is permitted, even on repeated termination.
    for mode in [1, 4] {
        for parking in [false, true] {
            let o = object(1, 8192).unwrap();
            let h = threads::install_exact(&t.space, o.clone(), 7).unwrap();
            let binding = publish(t, base, dh, h, 7);
            let (p, process) = spawn(b"/tests/ipc_probe".as_slice(), &dir, mode, 1);
            // SAFETY: unpublished task is exclusively owned until run().
            TARGET.store(unsafe { (*p).id }, Ordering::Release);
            STAGE.store(9, Ordering::Release);
            REACHED.store(false, Ordering::Release);
            RELEASE.store(false, Ordering::Release);
            PUBLICATIONS.store(0, Ordering::Release);
            PARK_CANCELS.store(0, Ordering::Release);
            run(p);
            wait(|| REACHED.load(Ordering::Acquire));
            assert!(endpoint(&o).state.lock().wait.front().is_null());
            assert!(directory(&dir).state.lock().wait.front().is_null());
            // SAFETY: paused live continuation and process observer pin p.
            assert_eq!(task::test_park_state(unsafe { &*p }), 0);
            let pressure = Pressure::new();
            if parking {
                STAGE.store(10, Ordering::Release);
            } else {
                process.terminate();
                process.terminate();
            }
            RELEASE.store(true, Ordering::Release);
            quiesce();
            assert_eq!(PARK_CANCELS.load(Ordering::Acquire), u64::from(parking));
            assert_eq!(PUBLICATIONS.load(Ordering::Acquire), u64::from(parking));
            assert_eq!(FORBIDDEN.load(Ordering::Acquire), 0);
            assert!(endpoint(&o).state.lock().wait.front().is_null());
            assert!(directory(&dir).state.lock().wait.front().is_null());
            drop(process);
            crate::task::drain_retirement();
            drop(pressure);
            remove(t, binding);
            threads::close(&t.space, h).unwrap();
            drop(o);
            assert_eq!(memory::free_count(), directory_baseline);
            crate::log!(
                "M8A_TEST wait-cancel PASS mode={} parking={} publications={} zero-free=1 exact=1\n",
                mode,
                u64::from(parking),
                PUBLICATIONS.load(Ordering::Acquire)
            );
            STAGE.store(0, Ordering::Release);
            TARGET.store(0, Ordering::Release);
        }
    }
    // Cancellation of blocked receive and open, including session teardown.
    for mode in [1, 4] {
        let o = object(1, 8192).unwrap();
        let h = threads::install_exact(&t.space, o.clone(), 7).unwrap();
        let binding = publish(t, base, dh, h, 7);
        let (p, process) = spawn(b"/tests/ipc_probe".as_slice(), &dir, mode, 1);
        run(p);
        wait(|| {
            if mode == 1 {
                !endpoint(&o).state.lock().wait.front().is_null()
            } else {
                !directory(&dir).state.lock().wait.front().is_null()
            }
        });
        let pressure = Pressure::new();
        process.terminate();
        quiesce();
        drop(pressure);
        drop(process);
        crate::task::drain_retirement();
        assert_eq!(FORBIDDEN.load(Ordering::Acquire), 0);
        assert!(endpoint(&o).state.lock().wait.front().is_null());
        remove(t, binding);
        threads::close(&t.space, h).unwrap();
        drop(o);
    }
    // Session teardown wakes open waiters and releases names without allocation.
    let final_object = object(1, 8).unwrap();
    let final_handle = threads::install_exact(&t.space, final_object.clone(), 7).unwrap();
    let final_binding = publish(t, base, dh, final_handle, 1);
    PASSED.store(false, Ordering::Release);
    let (p, process) = spawn(b"/tests/ipc_probe".as_slice(), &dir, 5, 1);
    run(p);
    wait(|| !directory(&dir).state.lock().wait.front().is_null());
    let pressure = Pressure::new();
    directory(&dir).teardown();
    assert_eq!(syscall(t, 20, final_binding), Err(-125));
    // Woken open cleanup may already have freed pages; that is not allocation.

    quiesce();
    assert!(PASSED.load(Ordering::Acquire));
    drop(process);
    crate::task::drain_retirement();
    drop(pressure);
    directory(&dir).teardown();
    threads::close(&t.space, final_binding).unwrap();
    threads::close(&t.space, final_handle).unwrap();
    drop(final_object);
    threads::close(&t.space, dh).unwrap();
    drop(dir);
    assert_eq!(memory::free_count(), baseline);
    // SAFETY: complete region belongs to the driver and has no remaining copies.
    unsafe {
        t.space.vm_call(4, base, 4 * 4096, 0).unwrap();
    }
    assert_eq!(memory::free_count(), initial);
    assert_eq!(crate::heap::counts(), initial_heap);
    assert_eq!(t.vm_owned.load(Ordering::Relaxed), 0);
    assert_vm_order();
    crate::log!(
        "M8A_TEST teardown PASS receive-cancel=1 open-cancel=1 lock-order=1 baseline={}\n",
        initial
    );
}

// Wake a registered endpoint head, then force its retry to sleep on VM or GRAPH.
// Two real syscall receivers retain FIFO admission across the nested wait. The
// cancellation cases skip that head without consuming its record. All delivery
// and cancellation after preparation run with no free frames.
fn nested_waits(t: &Task, base: u64, dir: &Shared<Object>, dh: u64) {
    for graph in [false, true] {
        for cancel in [false, true] {
            crate::log!(
                "M11B_TEST nested-begin lock={} cancel={}\n",
                if graph { "graph" } else { "vm" },
                cancel as u8
            );
            let frames = memory::free_count();
            let heap = crate::heap::counts();
            let o = Object::ipc(
                ENDPOINT,
                Kind::Endpoint(Endpoint::extended(2, 8192, 1).unwrap()),
            )
            .unwrap();
            let h = threads::install_exact(&t.space, o.clone(), 7).unwrap();
            let grant = threads::install_exact(&t.space, object(1, 8).unwrap(), 7).unwrap();
            let binding = publish(t, base, dh, h, 7);
            let attached = if graph { 256 } else { 0 };
            let (first, first_process) = spawn(b"/tests/ipc_probe", dir, 11 | attached, 1);
            let (second, second_process) = spawn(
                b"/tests/ipc_probe",
                dir,
                (if cancel { 11 } else { 12 }) | attached,
                1,
            );
            // SAFETY: both tasks are private before publication.
            unsafe {
                FIFO_IDS[0].store((*first).id, Ordering::Release);
                FIFO_IDS[1].store((*second).id, Ordering::Release);
                TARGET.store((*first).id, Ordering::Release);
            }
            REGISTRATIONS.store(0, Ordering::Release);
            SERVICES.store(0, Ordering::Release);
            let successes = SUCCESSES.load(Ordering::Acquire);
            STAGE.store(11, Ordering::Release);
            REACHED.store(false, Ordering::Release);
            RELEASE.store(false, Ordering::Release);
            run(first);
            wait(|| REGISTRATIONS.load(Ordering::Acquire) == 1);
            run(second);
            wait(|| REGISTRATIONS.load(Ordering::Acquire) == 2);
            for value in 1..=if cancel { 1u64 } else { 2u64 } {
                write(t, base + 4096, &value.to_le_bytes());
                if graph {
                    write(t, base + 256, &grant.to_le_bytes());
                    write(t, base + 264, &0u64.to_le_bytes());
                    let d = [64u64, 1, 0, h, base + 4096, 8, base + 256, 1];
                    // SAFETY: initialized integer descriptor, synchronously copied.
                    write(t, base, unsafe {
                        core::slice::from_raw_parts(d.as_ptr().cast(), 64)
                    });
                    assert_eq!(attachments::syscall(t, 25, base), Ok(8));
                } else {
                    assert_eq!(send(t, endpoint(&o), base + 4096, 8), Ok(8));
                }
            }
            wait(|| REACHED.load(Ordering::Acquire));
            let vm = (!graph).then(|| first_process.resident().unwrap());
            let graph_guard = graph.then(|| attachments::GRAPH.lock().unwrap());
            SLEEP_REGISTERED.store(false, Ordering::Release);
            STAGE.store(0, Ordering::Release);
            RELEASE.store(true, Ordering::Release);
            wait(|| SLEEP_REGISTERED.load(Ordering::Acquire));
            {
                let q = endpoint(&o).state.lock();
                assert_eq!(q.wait.front(), first);
                assert_eq!(q.wait.len(), 2);
                assert!(!q.consuming);
            }
            assert_eq!(SERVICES.load(Ordering::Acquire), 0);
            let pressure = Pressure::new();
            if cancel {
                // Expected admission order now starts with the surviving peer.
                FIFO_IDS[0].store(FIFO_IDS[1].load(Ordering::Acquire), Ordering::Release);
                FIFO_IDS[1].store(0, Ordering::Release);
                crate::log!("M11B_TEST nested cancel-request\n");
                first_process.terminate();
                crate::log!("M11B_TEST nested cancel-recorded\n");
                // Cancellation must remove endpoint membership even while the
                // contended lock is still owned by this driver.
                // On SMP the survivor can consume and leave before this driver
                // observes it at the head. Test the stable cancellation fact;
                // served() still verifies the survivor's FIFO identity below.
                wait(|| endpoint(&o).state.lock().wait.front() != first);
                crate::log!("M11B_TEST nested head-removed\n");
            }
            drop(graph_guard);
            drop(vm);
            quiesce();
            assert_eq!(SERVICES.load(Ordering::Acquire), if cancel { 1 } else { 2 });
            assert_eq!(
                SUCCESSES.load(Ordering::Acquire),
                successes + if cancel { 1 } else { 2 }
            );
            assert!(endpoint(&o).state.lock().wait.front().is_null());
            assert_eq!(endpoint(&o).state.lock().count, 0);
            drop(first_process);
            drop(second_process);
            task::drain_retirement();
            drop(pressure);
            remove(t, binding);
            threads::close(&t.space, h).unwrap();
            threads::close(&t.space, grant).unwrap();
            drop(o);
            attachments::drain();
            assert_eq!(memory::free_count(), frames);
            assert_eq!(crate::heap::counts(), heap);
            for id in &FIFO_IDS {
                id.store(0, Ordering::Release);
            }
            TARGET.store(0, Ordering::Release);
            crate::log!(
                "M11B_TEST nested-wait PASS lock={} cancel={} fifo=1 zero-free=1 exact=1\n",
                if graph { "graph" } else { "vm" },
                u8::from(cancel)
            );
        }
    }
}

//! Guest tests invoke the production namespace/backend. Timing hooks pause only
//! preemptible continuations, never spinlocks. No host filesystem supplies data.
use crate::{
    arch,
    fs_ref::{Pending, Retire, Strong},
    heap::Allocation,
    memory::{self, Frame},
    ramfs::Instance,
    sync::{Lock, PreemptGuard},
    task,
    vfs::{AccessContext, FsError, Kind, Location, Namespace},
};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
const CTX: AccessContext = AccessContext::Kernel;
static LONG_NAME: [u8; 9000] = [b'n'; 9000];
static LONG_OUTPUT: crate::vfs::Sleeping<[u8; 9001]> = crate::vfs::Sleeping::new([0; 9001]);
static ALLOC_LEFT: AtomicU64 = AtomicU64::new(u64::MAX);
pub fn allocation() -> Result<(), gultall_core::Error> {
    ALLOC_LEFT
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            if n == u64::MAX {
                Some(n)
            } else {
                n.checked_sub(1)
            }
        })
        .map(|_| ())
        .map_err(|_| gultall_core::Error::Exhausted)
}
fn current_id() -> u64 {
    let _g = PreemptGuard::new();
    let p = arch::cpu().current.load(Ordering::Acquire);
    // SAFETY: the current continuation pins task and immutable ID.
    unsafe { (*p).id }
}

static FIXTURE: Lock<Option<Strong<Fixture>>> = Lock::new(None);
static MODE: AtomicU64 = AtomicU64::new(0);
static READY: AtomicU64 = AtomicU64::new(0);
static DONE: AtomicU64 = AtomicU64::new(0);
static GO: AtomicBool = AtomicBool::new(false);
static FINISH: AtomicBool = AtomicBool::new(false);
static MASK: AtomicU64 = AtomicU64::new(0);
static TARGET: AtomicU64 = AtomicU64::new(0);
static STAGE: AtomicU64 = AtomicU64::new(0);
static REACHED: AtomicBool = AtomicBool::new(false);
static RELEASE: AtomicBool = AtomicBool::new(false);
static SUCCESS: AtomicU64 = AtomicU64::new(0);
static CANCEL_PTR: AtomicU64 = AtomicU64::new(0);
struct Fixture {
    ns: Namespace,
    root: Option<Location>,
    dir: Option<Location>,
    file: Option<Location>,
    instance: Option<Strong<Instance>>,
}
impl Retire for Fixture {
    fn retire(&mut self, p: &mut Pending) {
        p.release(self.root.take());
        p.release(self.dir.take());
        p.release(self.file.take());
        p.release(self.instance.take());
    }
}
fn wait(mut f: impl FnMut() -> bool) {
    let end = arch::by_index(0).ticks.load(Ordering::Relaxed) + 5000;
    while !f() {
        assert!(
            arch::by_index(0).ticks.load(Ordering::Relaxed) < end,
            "M9b deadline"
        );
        core::hint::spin_loop();
    }
}
fn quiesce() {
    wait(crate::qualification::quiescent);
}
pub fn checkpoint(stage: u64) {
    if STAGE.load(Ordering::Acquire) != stage {
        return;
    }
    let id = {
        let _g = PreemptGuard::new();
        let p = arch::cpu().current.load(Ordering::Acquire);
        // SAFETY: current execution pins task through this continuation.
        unsafe { (*p).id }
    };
    if id != TARGET.load(Ordering::Acquire) {
        return;
    }
    REACHED.store(true, Ordering::Release);
    wait(|| RELEASE.load(Ordering::Acquire));
}
fn world() -> Strong<Fixture> {
    let instance = Instance::new().unwrap();
    let ns = Namespace::new(&instance).unwrap();
    let root = ns.root().unwrap();
    let dir = ns.create(&CTX, &root, b"dir", Kind::Directory).unwrap();
    let file = ns.create(&CTX, &root, b"file", Kind::File).unwrap();
    Strong::new(Fixture {
        ns,
        root: Some(root),
        dir: Some(dir),
        file: Some(file),
        instance: Some(Instance::new().unwrap()),
    })
    .unwrap()
}
fn arm(mode: u64, stage: u64) {
    MODE.store(mode, Ordering::Release);
    STAGE.store(stage, Ordering::Release);
    TARGET.store(0, Ordering::Release);
    REACHED.store(false, Ordering::Release);
    RELEASE.store(false, Ordering::Release);
    READY.store(0, Ordering::Release);
    DONE.store(0, Ordering::Release);
    GO.store(false, Ordering::Release);
    FINISH.store(false, Ordering::Release);
    MASK.store(0, Ordering::Release);
    SUCCESS.store(0, Ordering::Release);
}
fn spawn(index: usize) {
    let p = task::construct(b"/tests/vfs_probe".as_slice(), b'F').unwrap();
    // SAFETY: unpublished exclusive task; IDs and cancellation token published first.
    unsafe {
        if index == 0 {
            TARGET.store((*p).id, Ordering::Release);
            CANCEL_PTR.store(p as u64, Ordering::Release);
        }
        task::publish(p, index % arch::CPU_COUNT.load(Ordering::Relaxed) as usize);
    }
}
fn finish() {
    RELEASE.store(true, Ordering::Release);
    FINISH.store(true, Ordering::Release);
    quiesce();
    STAGE.store(0, Ordering::Release);
    drop(FIXTURE.lock().take());
}
pub fn hook() {
    let f = FIXTURE.lock().as_ref().unwrap().clone();
    let root = f.root.as_ref().unwrap();
    let dir = f.dir.as_ref().unwrap();
    let file = f.file.as_ref().unwrap();
    let cpu = {
        let _g = PreemptGuard::new();
        arch::cpu().index
    };
    MASK.fetch_or(1u64 << cpu, Ordering::Relaxed);
    READY.fetch_add(1, Ordering::Release);
    wait(|| GO.load(Ordering::Acquire));
    let primary = current_id() == TARGET.load(Ordering::Acquire);
    match MODE.load(Ordering::Acquire) {
        1 => {
            match f.ns.create(&CTX, dir, b"winner", Kind::File) {
                Ok(_) => {
                    SUCCESS.fetch_add(1, Ordering::Relaxed);
                }
                Err(FsError::Exists) => {}
                Err(e) => panic!("create race {e:?}"),
            };
        }
        2 | 9 => {
            if primary {
                let got = f.ns.resolve(&CTX, root, b"dir").unwrap();
                assert!(got.same(dir));
                SUCCESS.store(1, Ordering::Release);
            } else if MODE.load(Ordering::Acquire) == 2 {
                f.ns.mount(&CTX, dir, f.instance.as_ref().unwrap()).unwrap();
            } else {
                f.ns.remove(&CTX, root, b"dir", true).unwrap();
            }
        }
        3 => {
            assert_eq!(
                f.ns.mount(&CTX, dir, f.instance.as_ref().unwrap()),
                Err(FsError::NotFound)
            );
        }
        4 => {
            assert_eq!(
                f.ns.create(&CTX, dir, b"late", Kind::File).err(),
                Some(FsError::NotFound)
            );
        }
        5 => {
            if primary {
                f.ns.remove(&CTX, root, b"dir", true).unwrap();
            } else {
                assert_eq!(
                    f.ns.mount(&CTX, dir, f.instance.as_ref().unwrap()),
                    Err(FsError::NotFound)
                );
            }
        }
        8 => {
            if primary {
                f.ns.mount(&CTX, dir, f.instance.as_ref().unwrap()).unwrap();
            } else {
                assert_eq!(f.ns.remove(&CTX, root, b"dir", true), Err(FsError::Busy));
            }
        }
        10 => {
            if primary {
                f.ns.create(&CTX, dir, b"wins", Kind::File).unwrap();
            } else {
                assert_eq!(
                    f.ns.remove(&CTX, root, b"dir", true),
                    Err(FsError::NotEmpty)
                );
            }
        }
        6 => {
            let count = f.ns.write(&CTX, file, 0, &[0x6b; 1024]).unwrap();
            assert_eq!(count, 512);
        }
        7 => {
            let id = {
                let _g = PreemptGuard::new();
                let p = arch::cpu().current.load(Ordering::Acquire);
                // SAFETY: current execution owns task and immutable ID.
                unsafe { (*p).id }
            };
            let name = number_name(id);
            let own = f.ns.create(&CTX, dir, &name, Kind::File).unwrap();
            for n in 0..40u64 {
                assert_eq!(f.ns.write(&CTX, &own, n * 4096, &[0x72; 32]), Ok(32));
                let mut buf = [0; 32];
                assert_eq!(f.ns.read(&CTX, &own, n * 4096, &mut buf), Ok(32));
                assert_eq!(buf, [0x72; 32]);
                assert_eq!(f.ns.write(&CTX, file, n * 32, &[0x39; 32]), Ok(32));
            }
            f.ns.remove(&CTX, dir, &name, false).unwrap();
        }
        _ => panic!("invalid VFS test mode"),
    }
    DONE.fetch_add(1, Ordering::Release);
    wait(|| FINISH.load(Ordering::Acquire));
}
#[inline(never)]
fn basics() {
    let baseline = memory::free_count();
    {
        let f = world();
        let ns = &f.ns;
        let root = f.root.as_ref().unwrap();
        let dir = f.dir.as_ref().unwrap();
        let file = f.file.as_ref().unwrap();
        assert!(
            ns.resolve(&CTX, dir, b"//dir/./../dir//")
                .unwrap()
                .same(dir)
        );
        assert!(ns.resolve(&CTX, root, b"/../../").unwrap().same(root));
        assert_eq!(ns.resolve(&CTX, root, b"").err(), Some(FsError::NotFound));
        assert_eq!(
            ns.resolve(&CTX, root, b"a\0b").err(),
            Some(FsError::Invalid)
        );
        assert_eq!(
            ns.resolve(&CTX, root, b"file/..").err(),
            Some(FsError::NotDirectory)
        );
        assert_eq!(
            ns.resolve(&CTX, root, b"file/").err(),
            Some(FsError::NotDirectory)
        );
        assert_eq!(
            ns.create(&CTX, root, b"dir", Kind::File).err(),
            Some(FsError::Exists)
        );
        assert_eq!(ns.remove(&CTX, root, b".", true), Err(FsError::Invalid));
        assert_eq!(
            ns.remove(&CTX, root, b"dir", false),
            Err(FsError::IsDirectory)
        );
        let other = ns.resolve(&CTX, root, b"file").unwrap();
        assert!(other.same(file));
        assert_eq!(ns.write(&CTX, file, 0, b"hello"), Ok(5));
        let frames = memory::free_count();
        assert_eq!(ns.write(&CTX, &other, 1, b"i"), Ok(1));
        assert_eq!(memory::free_count(), frames);
        let mut bytes = [0; 8];
        assert_eq!(ns.read(&CTX, file, 0, &mut bytes), Ok(5));
        assert_eq!(&bytes[..5], b"hillo");
        assert_eq!(ns.write(&CTX, file, u64::MAX, b"x"), Err(FsError::Overflow));
        assert_eq!(ns.write(&CTX, file, u64::MAX, b""), Ok(0));
        for at in [4094, 4096 * 16, 4096 * 256, 4096 * 65536, 1u64 << 63] {
            assert_eq!(ns.write(&CTX, file, at, b"abcde"), Ok(5));
            let mut buf = [0xff; 7];
            assert_eq!(ns.read(&CTX, &other, at - 2, &mut buf), Ok(7));
            assert_eq!(&buf, b"\0\0abcde");
        }
        ns.truncate(&CTX, file, 2).unwrap();
        ns.truncate(&CTX, file, 8192).unwrap();
        let mut buf = [0xff; 64];
        assert_eq!(ns.read(&CTX, file, 2, &mut buf), Ok(64));
        assert_eq!(buf, [0; 64]);
        ns.remove(&CTX, root, b"file", false).unwrap();
        assert!(!file.attached() && !other.attached());
        assert_eq!(ns.write(&CTX, &other, 0, b"kept"), Ok(4));
        let replacement = ns.create(&CTX, root, b"file", Kind::File).unwrap();
        assert!(!replacement.same(file));
        assert_eq!(ns.metadata(&CTX, &replacement).unwrap().size, 0);
        let mut output = [0xaa; 128];
        assert_eq!(ns.path(&CTX, file, &mut output), Err(FsError::NotFound));
        assert_eq!(ns.path(&CTX, dir, &mut output[..1]), Err(FsError::Range));
        assert!(output.iter().all(|&v| v == 0xaa));
        let n = ns.path(&CTX, dir, &mut output).unwrap();
        assert_eq!(&output[..n], b"/dir");
        let mut cookie = 0;
        let mut count = 0;
        while let Some(e) = ns.enumerate(&CTX, root, cookie, &mut output).unwrap() {
            assert!(e.next_cookie > cookie);
            cookie = e.next_cookie;
            count += 1;
        }
        assert_eq!(count, 4);
        let old = ns.create(&CTX, root, b"cookie", Kind::File).unwrap();
        let last = ns
            .enumerate(&CTX, root, cookie, &mut output)
            .unwrap()
            .unwrap()
            .next_cookie;
        ns.remove(&CTX, root, b"cookie", false).unwrap();
        drop(old);
        ns.create(&CTX, root, b"cookie", Kind::File).unwrap();
        assert!(
            ns.enumerate(&CTX, root, last, &mut output)
                .unwrap()
                .unwrap()
                .next_cookie
                > last
        );
        ns.remove(&CTX, root, b"cookie", false).unwrap();
        assert_eq!(ns.enumerate(&CTX, root, 0, &mut []), Err(FsError::Range));
        let child = ns.create(&CTX, dir, b"child", Kind::Directory).unwrap();
        let independent = ns.resolve(&CTX, root, b"dir/child").unwrap();
        ns.remove(&CTX, dir, b"child", true).unwrap();
        ns.remove(&CTX, root, b"dir", true).unwrap();
        assert!(!child.attached() && !independent.attached() && !dir.attached());
        assert_eq!(
            ns.create(&CTX, &child, b"no", Kind::File).err(),
            Some(FsError::NotFound)
        );
        assert!(ns.resolve(&CTX, &child, b"..").unwrap().same(dir));
        assert!(ns.resolve(&CTX, &child, b"../..").unwrap().same(root));
        assert_eq!(
            ns.path(&CTX, &independent, &mut output),
            Err(FsError::NotFound)
        );
        let recreated = ns.create(&CTX, root, b"dir", Kind::Directory).unwrap();
        assert!(!recreated.same(dir));
        assert!(ns.resolve(&CTX, &child, b"..").unwrap().same(dir));
    }
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "M9B_TEST namespace PASS paths=1 identities=1 detached=1 enumeration=1 sparse=1 reuse=1 truncate=1 exact=1\n"
    );
}
#[inline(never)]
fn mounts() {
    let baseline = memory::free_count();
    {
        let f = world();
        let ns = &f.ns;
        let root = f.root.as_ref().unwrap();
        let dir = f.dir.as_ref().unwrap();
        let target = ns.create(&CTX, dir, b"mount", Kind::Directory).unwrap();
        ns.mount(&CTX, &target, f.instance.as_ref().unwrap())
            .unwrap();
        let mounted = ns.resolve(&CTX, root, b"dir/mount").unwrap();
        assert!(!mounted.same(&target));
        assert!(ns.resolve(&CTX, &mounted, b"..").unwrap().same(dir));
        assert_eq!(ns.remove(&CTX, dir, b"mount", true), Err(FsError::Busy));
        assert_eq!(ns.remove(&CTX, root, b"dir", true), Err(FsError::Busy));
        assert_eq!(
            ns.mount(&CTX, &target, &Instance::new().unwrap()),
            Err(FsError::Busy)
        );
        assert_eq!(
            ns.mount(&CTX, root, &Instance::new().unwrap()),
            Err(FsError::Busy)
        );
        let mut output = [0; 16];
        let entry = ns.enumerate(&CTX, dir, 2, &mut output).unwrap().unwrap();
        assert_eq!(&output[..entry.name_len], b"mount");
        assert_eq!(entry.inode, mounted.metadata(&CTX).unwrap().inode);
        let a = ns.create(&CTX, &mounted, b"a", Kind::File).unwrap();
        ns.write(&CTX, &a, 0, b"second filesystem").unwrap();
        assert_ne!(
            ns.metadata(&CTX, &a).unwrap().instance,
            ns.metadata(&CTX, root).unwrap().instance
        );
        let nested = ns
            .create(&CTX, &mounted, b"nested", Kind::Directory)
            .unwrap();
        ns.mount(&CTX, &nested, &Instance::new().unwrap()).unwrap();
        let nested_root = ns.resolve(&CTX, root, b"dir/mount/nested").unwrap();
        assert!(
            ns.resolve(&CTX, &nested_root, b"..")
                .unwrap()
                .same(&mounted)
        );
        assert_eq!(
            ns.remove(&CTX, &mounted, b"nested", true),
            Err(FsError::Busy)
        );
        assert_eq!(
            ns.mount(&CTX, &nested_root, &Instance::new().unwrap()),
            Err(FsError::Busy)
        );
        let mut buf = [0; 64];
        let n = ns.path(&CTX, &nested_root, &mut buf).unwrap();
        assert_eq!(&buf[..n], b"/dir/mount/nested");
        assert_eq!(
            ns.mount(&CTX, dir, f.instance.as_ref().unwrap()),
            Err(FsError::Busy)
        );
        let hidden = ns
            .create(&CTX, &target, b"hidden", Kind::Directory)
            .unwrap();
        assert_eq!(
            ns.mount(&CTX, &hidden, &Instance::new().unwrap()),
            Err(FsError::Busy)
        );
    }
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "M9B_TEST mounts PASS instances=3 nested=1 parent=1 protected=1 aliases=1 hidden=1 exact=1\n"
    );
}
#[inline(never)]
fn failures() {
    let baseline = memory::free_count();
    {
        let f = world();
        let ns = &f.ns;
        let root = f.root.as_ref().unwrap();
        let file = f.file.as_ref().unwrap();
        // Frame allocation failures cross constructor/name/location/index/content
        // sites. Fresh large names force backing despite populated metadata slabs.
        let mut completed = false;
        let mut attempts = 0;
        for budget in 0..40 {
            let before = memory::free_count();
            let name = &LONG_NAME[..];
            memory::fail_after(budget);
            let result = ns.create(&CTX, root, name, Kind::File);
            memory::fail_after(u64::MAX);
            match result {
                Ok(loc) => {
                    assert!(ns.resolve(&CTX, root, name).unwrap().same(&loc));
                    let mut buf = LONG_OUTPUT.lock().unwrap();
                    assert_eq!(ns.path(&CTX, &loc, &mut buf[..]), Ok(9001));
                    assert_eq!(&buf[1..], name);
                    ns.remove(&CTX, root, name, false).unwrap();
                    drop(loc);
                    completed = true;
                }
                Err(FsError::NoMemory) => {
                    assert_eq!(ns.resolve(&CTX, root, name).err(), Some(FsError::NotFound));
                    attempts += 1;
                }
                Err(e) => panic!("create failure {e:?}"),
            };
            assert_eq!(memory::free_count(), before);
            if completed {
                break;
            }
        }
        assert!(completed && attempts > 0);
        for budget in 0..18 {
            let before = memory::free_count();
            memory::fail_after(budget);
            let result = ns.write(&CTX, file, 1u64 << 50, &[0x51; 4096]);
            memory::fail_after(u64::MAX);
            if let Ok(n) = result {
                assert!(n > 0 && n <= 4096);
                let mut out = [0; 4096];
                assert_eq!(ns.read(&CTX, file, 1u64 << 50, &mut out[..n]), Ok(n));
                assert!(out[..n].iter().all(|&b| b == 0x51));
            } else {
                assert_eq!(result, Err(FsError::NoMemory));
                assert_eq!(ns.metadata(&CTX, file).unwrap().size, 0);
            }
            ns.truncate(&CTX, file, 0).unwrap();
            assert_eq!(memory::free_count(), before);
        }
        // A preexisting first page guarantees a committed prefix before the missing
        // next page fails. Retry completes the suffix without duplicating pages.
        ns.write(&CTX, file, 0, b"x").unwrap();
        memory::fail_after(0);
        assert_eq!(ns.write(&CTX, file, 4090, &[0x42; 32]), Ok(6));
        assert_eq!(ns.metadata(&CTX, file).unwrap().size, 4096);
        memory::fail_after(u64::MAX);
        assert_eq!(ns.write(&CTX, file, 4096, &[0x42; 26]), Ok(26));
        let mut buf = [0; 32];
        assert_eq!(ns.read(&CTX, file, 4090, &mut buf), Ok(32));
        assert_eq!(buf, [0x42; 32]);
        // Actual exhaustion: embed the ownership chain in frames, no allocation to
        // keep exhaustion bookkeeping or to perform prepared mutation/retirement.
        let before = memory::free_count();
        let mut frames = 0u64;
        while let Ok(frame) = Frame::alloc() {
            // SAFETY: private frame stores its successor before transfer to test list.
            unsafe {
                frame.test_store(frames);
            }
            frames = frame.into_raw();
        }
        assert_eq!(memory::free_count(), 0);
        ns.truncate(&CTX, file, 1).unwrap();
        ns.remove(&CTX, root, b"file", false).unwrap();
        assert!(!file.attached());
        drop(f); // Namespace, detached data and ancestry retire while out of RAM.
        while frames != 0 {
            // SAFETY: list owns each frame exactly once; capture link before free.
            unsafe {
                let frame = Frame::from_raw(frames);
                frames = frame.test_load();
                drop(frame);
            }
        }
        assert!(memory::free_count() >= before);
    }
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "M9B_TEST failures PASS create-rollback=1 index-rollback=1 short-write=1 retry=1 zero-free=1 exact=1\n"
    );
}
#[inline(never)]
fn depths() {
    let baseline = memory::free_count();
    {
        let f = world();
        let root = f.root.as_ref().unwrap();
        let mut at = root.clone();
        for _ in 0..1200 {
            at = f.ns.create(&CTX, &at, b"d", Kind::Directory).unwrap();
        }
        let mut name = Allocation::new(3000, 1).unwrap();
        name.as_mut_slice().fill(b'x');
        f.ns.path(&CTX, &at, name.as_mut_slice()).unwrap();
        for n in 0u64..300 {
            f.ns.create(&CTX, &at, &number_name(n), Kind::File)
                .unwrap_or_else(|e| panic!("wide create {e:?}"));
        }
        drop(at);
        drop(f);
    }
    assert_eq!(memory::free_count(), baseline);
    crate::log!("M9B_TEST retirement PASS depth=1200 width=300 iterative=1 exact=1\n");
}
#[inline(never)]
fn races() {
    let baseline = memory::free_count();
    arm(1, 0);
    *FIXTURE.lock() = Some(world());
    for i in 0..4 {
        spawn(i);
    }
    wait(|| READY.load(Ordering::Acquire) == 4);
    GO.store(true, Ordering::Release);
    wait(|| DONE.load(Ordering::Acquire) == 4);
    assert_eq!(SUCCESS.load(Ordering::Acquire), 1);
    finish();
    assert_eq!(memory::free_count(), baseline);
    contended(2, 1); // lookup wins attachment; both genuinely contend on parent
    contended(9, 1); // lookup's pinned result survives later removal
    // Attachment prepared against the old membership cannot resurrect it.
    arm(3, 4);
    *FIXTURE.lock() = Some(world());
    spawn(0);
    GO.store(true, Ordering::Release);
    wait(|| REACHED.load(Ordering::Acquire));
    {
        let f = FIXTURE.lock().as_ref().unwrap().clone();
        f.ns.remove(&CTX, f.root.as_ref().unwrap(), b"dir", true)
            .unwrap();
        f.ns.create(&CTX, f.root.as_ref().unwrap(), b"dir", Kind::Directory)
            .unwrap();
    }
    RELEASE.store(true, Ordering::Release);
    wait(|| DONE.load(Ordering::Acquire) == 1);
    finish();
    assert_eq!(memory::free_count(), baseline);
    // Create preparation loses to removal; no late child appears in detached dir.
    arm(4, 2);
    *FIXTURE.lock() = Some(world());
    spawn(0);
    GO.store(true, Ordering::Release);
    wait(|| REACHED.load(Ordering::Acquire));
    {
        let f = FIXTURE.lock().as_ref().unwrap().clone();
        f.ns.remove(&CTX, f.root.as_ref().unwrap(), b"dir", true)
            .unwrap();
    }
    RELEASE.store(true, Ordering::Release);
    wait(|| DONE.load(Ordering::Acquire) == 1);
    finish();
    assert_eq!(memory::free_count(), baseline);
    contended(5, 3); // removal wins mount attachment
    contended(8, 7); // mount attachment wins removal
    contended(10, 8); // child publication wins empty-directory removal
    arm(7, 0);
    *FIXTURE.lock() = Some(world());
    for i in 0..4 {
        spawn(i);
    }
    wait(|| READY.load(Ordering::Acquire) == 4);
    if arch::CPU_COUNT.load(Ordering::Relaxed) > 1 {
        assert!(MASK.load(Ordering::Relaxed).count_ones() > 1);
    }
    GO.store(true, Ordering::Release);
    wait(|| DONE.load(Ordering::Acquire) == 4);
    finish();
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "M9B_TEST races PASS exclusive=1 lookup=1 attachment=1 removal=1 create=1 workers=4 shared-io=1 exact=1\n"
    );
}
pub fn integration() {
    cursor_scaling();
    quiesce();
    basics();
    mounts();
    failures();
    metadata_failures();
    retained_teardown();
    cancellation();
    depths();
    races();
    crate::log!("M9B_TEST complete PASS\n");
}

fn number_name(n: u64) -> [u8; 16] {
    let mut bytes = [b'0'; 16];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = b"0123456789abcdef"[((n >> (i * 4)) & 15) as usize];
    }
    bytes
}

fn contended(mode: u64, stage: u64) {
    let baseline = memory::free_count();
    arm(mode, stage);
    *FIXTURE.lock() = Some(world());
    spawn(0);
    GO.store(true, Ordering::Release);
    wait(|| REACHED.load(Ordering::Acquire));
    let waits = crate::threads::tests::VM_WAITS.load(Ordering::Relaxed);
    spawn(1);
    wait(|| crate::threads::tests::VM_WAITS.load(Ordering::Relaxed) > waits);
    RELEASE.store(true, Ordering::Release);
    wait(|| DONE.load(Ordering::Acquire) == 2);
    finish();
    assert_eq!(memory::free_count(), baseline);
}
#[inline(never)]
fn metadata_failures() {
    let baseline = memory::free_count();
    crate::ramfs::test_identity_exhaustion();
    {
        let f = world();
        f.ns.test_cookie_exhaustion(f.dir.as_ref().unwrap());
    }
    let mut constructor_sites = 0;
    for budget in 0..20 {
        ALLOC_LEFT.store(budget, Ordering::Relaxed);
        let result = (|| {
            let instance = Instance::new()?;
            Namespace::new(&instance)
        })();
        ALLOC_LEFT.store(u64::MAX, Ordering::Relaxed);
        match result {
            Ok(ns) => {
                drop(ns);
                constructor_sites = budget;
                break;
            }
            Err(e) => assert_eq!(e, FsError::NoMemory),
        }
        assert_eq!(memory::free_count(), baseline);
    }
    assert_eq!(constructor_sites, 5);
    let f = world();
    let root = f.root.as_ref().unwrap();
    for budget in 0..=2 {
        let before = memory::free_count();
        ALLOC_LEFT.store(budget, Ordering::Relaxed);
        let result = f.ns.resolve(&CTX, root, b"/dir");
        ALLOC_LEFT.store(u64::MAX, Ordering::Relaxed);
        if budget < 2 {
            assert_eq!(result.err(), Some(FsError::NoMemory));
        } else {
            assert!(result.unwrap().same(f.dir.as_ref().unwrap()));
        }
        assert_eq!(memory::free_count(), before);
    }
    drop(f);
    let mut create_sites = 0;
    for budget in 0..40 {
        let f = world();
        let root = f.root.as_ref().unwrap();
        let before = memory::free_count();
        ALLOC_LEFT.store(budget, Ordering::Relaxed);
        let result = f.ns.create(&CTX, root, b"site", Kind::File);
        ALLOC_LEFT.store(u64::MAX, Ordering::Relaxed);
        match result {
            Ok(loc) => {
                f.ns.remove(&CTX, root, b"site", false).unwrap();
                drop(loc);
                assert_eq!(memory::free_count(), before);
                create_sites = budget;
                break;
            }
            Err(e) => {
                assert_eq!(e, FsError::NoMemory);
                assert_eq!(
                    f.ns.resolve(&CTX, root, b"site").err(),
                    Some(FsError::NotFound)
                );
                assert_eq!(memory::free_count(), before);
            }
        }
    }
    assert_eq!(create_sites, 6); // inode, name, membership, returned location, both index links
    let mut mount_sites = 0;
    for budget in 0..40 {
        let f = world();
        let before = memory::free_count();
        ALLOC_LEFT.store(budget, Ordering::Relaxed);
        let result =
            f.ns.mount(&CTX, f.dir.as_ref().unwrap(), f.instance.as_ref().unwrap());
        ALLOC_LEFT.store(u64::MAX, Ordering::Relaxed);
        match result {
            Ok(()) => {
                mount_sites = budget;
                break;
            }
            Err(e) => {
                assert_eq!(e, FsError::NoMemory);
                assert!(
                    f.ns.resolve(&CTX, f.root.as_ref().unwrap(), b"dir")
                        .unwrap()
                        .same(f.dir.as_ref().unwrap())
                );
                assert_eq!(memory::free_count(), before);
            }
        }
    }
    assert_eq!(mount_sites, 4);
    // Every private radix node on the maximum-width insertion path can fail.
    for budget in 0..=14 {
        let f = world();
        let file = f.file.as_ref().unwrap();
        let before = memory::free_count();
        ALLOC_LEFT.store(budget, Ordering::Relaxed);
        let result = file.write(&CTX, 1u64 << 63, b"x");
        ALLOC_LEFT.store(u64::MAX, Ordering::Relaxed);
        if budget < 14 {
            assert_eq!(result, Err(FsError::NoMemory));
            assert_eq!(file.metadata(&CTX).unwrap().size, 0);
        } else {
            assert_eq!(result, Ok(1));
            file.truncate(&CTX, 0).unwrap();
        }
        assert_eq!(memory::free_count(), before);
    }
    static INPUT: [u8; 8192] = [0x85; 8192];
    for budget in 0..=15 {
        let f = world();
        let file = f.file.as_ref().unwrap();
        ALLOC_LEFT.store(budget, Ordering::Relaxed);
        let result = file.write(&CTX, 0, &INPUT);
        ALLOC_LEFT.store(u64::MAX, Ordering::Relaxed);
        if budget < 14 {
            assert_eq!(result, Err(FsError::NoMemory));
            assert_eq!(file.metadata(&CTX).unwrap().size, 0);
        } else {
            let n = result.unwrap();
            assert_eq!(n, if budget == 14 { 4096 } else { 8192 });
            assert_eq!(file.metadata(&CTX).unwrap().size, n as u64);
            let mut out = [0; 512];
            for at in (0..n).step_by(512) {
                assert_eq!(file.read(&CTX, at as u64, &mut out), Ok(512));
                assert_eq!(out, [0x85; 512]);
            }
            assert_eq!(file.read(&CTX, n as u64, &mut out), Ok(0));
        }
    }
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "M9B_TEST metadata-failures PASS constructors=5 locations=2 create-sites=6 mount-sites=4 radix-sites=14 identity=1 cookie=1 exact=1\n"
    );
}
#[inline(never)]
fn retained_teardown() {
    let baseline = memory::free_count();
    let kept = {
        let f = world();
        let file = f.file.as_ref().unwrap().clone();
        file.write(&CTX, 0, b"survives").unwrap();
        file
    };
    let mut buf = [0; 8];
    assert_eq!(kept.read(&CTX, 0, &mut buf), Ok(8));
    assert_eq!(&buf, b"survives");
    kept.write(&CTX, 0, b"retained").unwrap();
    drop(kept);
    assert_eq!(memory::free_count(), baseline);
}
#[inline(never)]
fn cancellation() {
    let baseline = memory::free_count();
    arm(6, 6);
    *FIXTURE.lock() = Some(world());
    spawn(0);
    GO.store(true, Ordering::Release);
    wait(|| REACHED.load(Ordering::Acquire));
    let p = CANCEL_PTR.load(Ordering::Acquire) as *mut task::Task;
    // SAFETY: the hook is held at a test barrier, so task/process cannot retire.
    let process = unsafe { (*p).space.clone() };
    process.terminate();
    RELEASE.store(true, Ordering::Release);
    wait(|| DONE.load(Ordering::Acquire) == 1);
    {
        let f = FIXTURE.lock().as_ref().unwrap().clone();
        let file = f.file.as_ref().unwrap();
        assert_eq!(file.metadata(&CTX).unwrap().size, 512);
        let mut bytes = [0u8; 512];
        assert_eq!(file.read(&CTX, 0, &mut bytes), Ok(512));
        assert_eq!(bytes, [0x6b; 512]);
    }
    finish();
    drop(process);
    crate::task::drain_retirement();
    assert_eq!(memory::free_count(), baseline);
    crate::log!("M9B_TEST cancellation PASS prefix=512 preserved=1 cleanup=1 exact=1\n");
}

// Deterministic crossed-link counts, including reverse scans and revisiting
// components, exercise the actual snapshot cursor rather than host timings.
fn cursor_scaling() {
    use crate::fs_bytes::Bytes;
    use crate::heap::Segmented;
    for len in [9000, 18000, 36000, 72000] {
        let mut bytes = Segmented::new(len).unwrap();
        for chunk in bytes.segments_mut() {
            chunk.fill(b'x');
        }
        let reader = bytes.cursor();
        for i in 0..len {
            assert_eq!(reader.byte(i), b'x');
        }
        for i in (0..len).rev() {
            assert_eq!(reader.byte(i), b'x');
        }
        assert!(reader.steps() <= 2 * len.div_ceil(4000));
        crate::log!(
            "M13A FS-001 cursor PASS bytes={} crossed-links={}\n",
            len,
            reader.steps()
        );
    }
}

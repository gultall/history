//! Installed-guest observations for the private ELF fixture virtual addresses.
use crate::memory::Space;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use gultall_core::Error;

pub(crate) const LATE: u64 = 0x4000_0200_0000;
pub(crate) const FAIL: u64 = 0x4100_0200_0000;

static DIGEST_DELAY_ARMED: AtomicBool = AtomicBool::new(true);
static DIGEST_DELAY_ACTIVE: AtomicBool = AtomicBool::new(false);
static FIRST_RETIRED_ROOT: AtomicU64 = AtomicU64::new(0);
static RETIRED_DURING_DIGEST: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn table_allocation(
    root: u64,
    address: u64,
    shift: u32,
    live: bool,
) -> Result<(), Error> {
    // Refuse the second intermediate allocation after the private data frame
    // and the first table already exist. The eager map uses live=false.
    if live && address == FAIL && shift == 30 {
        crate::log!("M39D PAGE_IN_OOM root={root:#x} va={address:#x}\n");
        return Err(Error::Exhausted);
    }
    Ok(())
}

pub(crate) fn installed(space: &Space, address: u64, fault: bool) {
    if address == LATE {
        crate::log!(
            "M39D PAGE_IN root={:#x} va={address:#x} fault={fault}\n",
            space.cr3().value(),
        );
    }
}

pub(crate) fn retired(root: u64) {
    crate::log!("M39D MAPPINGS_RETIRED root={root:#x}\n");
}

pub(crate) fn completed(root: u64) {
    if !DIGEST_DELAY_ACTIVE.load(Ordering::Acquire) {
        return;
    }
    // Only the single global reaper calls completed().
    let first = FIRST_RETIRED_ROOT.load(Ordering::Relaxed);
    if first == 0 {
        FIRST_RETIRED_ROOT.store(root, Ordering::Relaxed);
    } else if first == root {
        return;
    }
    // Log before releasing the count so the witness line is serialized
    // strictly before crash_digest_delay can observe >= 2 and log END.
    crate::log!("M39D REAPER_RETIRED_DURING_DIGEST root={root:#x}\n");
    RETIRED_DURING_DIGEST.fetch_add(1, Ordering::Release);
}

pub(crate) fn crash_digest_delay(id: u64, disk_backed: bool) {
    if !disk_backed || !DIGEST_DELAY_ARMED.swap(false, Ordering::AcqRel) {
        return;
    }
    // Log START before arming ACTIVE so any witness line that observes
    // ACTIVE is serialized strictly after START.
    crate::log!("M39D CRASH_DIGEST_DELAY_START id={id}\n");
    DIGEST_DELAY_ACTIVE.store(true, Ordering::Release);
    let deadline = crate::clock::monotonic_ns()
        .unwrap_or(0)
        .saturating_add(3_000_000_000);
    while RETIRED_DURING_DIGEST.load(Ordering::Acquire) < 2
        && crate::clock::monotonic_ns().unwrap_or(deadline) < deadline
    {
        core::hint::spin_loop();
    }
    let retired = RETIRED_DURING_DIGEST.load(Ordering::Acquire);
    DIGEST_DELAY_ACTIVE.store(false, Ordering::Release);
    crate::log!("M39D CRASH_DIGEST_DELAY_END id={id} retired={retired}\n");
}

// The installed disk fixture has a file-backed segment at this address.
pub(crate) const DISK_IO: u64 = 0x4200_0200_0000;

const CANCEL: u64 = 0x4300_0200_0000;

pub(crate) fn cancel_executable_fill(space: &Space, address: u64, access: u64, fault: bool) {
    if address != CANCEL {
        return;
    }
    assert!(fault && access == 4);
    // SAFETY: the running continuation owns its current task and the address
    // space through this hook. The VM lock is free during the executable read.
    let task = unsafe { &*crate::task::current() };
    assert!(core::ptr::eq(space, &task.space.space));
    crate::log!(
        "M40A EXEC_PAGE_IN_CANCEL root={:#x} va={address:#x} tid={}\n",
        space.cr3().value(),
        task.id,
    );
    task.space.terminate();
}

pub(crate) fn disk_read(space: &Space, address: u64) -> crate::vfs::FsResult<()> {
    if address == LATE {
        crate::log!(
            "M39D DISK_PAGE_READ root={:#x} va={address:#x}\n",
            space.cr3().value()
        );
    }
    if address == DISK_IO {
        crate::log!(
            "M39D DISK_PAGE_IO root={:#x} va={address:#x}\n",
            space.cr3().value()
        );
        return Err(crate::vfs::FsError::Io);
    }
    Ok(())
}

//! Native x86-64 Gultall ABI. See docs/SYSCALLS.md.
#![no_std]
#[repr(C)]
pub struct ThreadDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub entry: u64,
    pub argument: u64,
    pub stack_bytes: u64,
}
#[repr(C)]
pub struct MutexDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub reserved: u64,
}
const _: () = assert!(core::mem::size_of::<ThreadDesc>() == 48);
const _: () = assert!(core::mem::size_of::<MutexDesc>() == 32);
/// Invoke the native ABI, returning the signed RAX value.
///
/// # Safety
/// Caller must satisfy the memory, lifetime and synchronization requirements in
/// docs/SYSCALLS.md. In particular VM operations may invalidate Rust references.
pub unsafe fn raw(mut n: u64, a: u64, b: u64, c: u64) -> i64 {
    // SAFETY: caller guarantees the syscall-specific contract. Memory and flags
    // are conservatively clobbered; only RCX/R11 and RAX are register outputs.
    unsafe {
        core::arch::asm!("syscall", inlateout("rax") n, in("rdi") a, in("rsi") b, in("rdx") c, lateout("rcx") _, lateout("r11") _);
    }
    n as i64
}
/// Submit a bounded diagnostic record to the M42b qualification kernel.
pub fn performance_trace(record: &[u8]) -> i64 {
    // SAFETY: the profile call only reads the counted bytes synchronously.
    unsafe { raw(0x16c, record.as_ptr() as u64, record.len() as u64, 0) }
}

/// Call 63. Sets the current thread's FS base. Zero clears it.
/// Returns zero on success or -EINVAL for an out-of-range base.
///
/// # Safety
/// The caller must satisfy the active runtime's TLS requirements and keep
/// FS-relative storage valid for all subsequent accesses on this thread.
pub unsafe fn tcb_set(base: usize) -> i64 {
    // SAFETY: the caller supplies the thread's TLS storage contract.
    unsafe { raw(63, base as u64, 0, 0) }
}

/// Call 64. Park for a relative monotonic duration in nanoseconds.
/// Returns zero or -EOVERFLOW or -ECANCELED.
pub fn nanosleep(duration_ns: u64) -> i64 {
    // SAFETY: the syscall takes only a scalar and retains no caller memory.
    unsafe { raw(64, duration_ns, 0, 0) }
}

#[repr(C)]
struct FutexDesc {
    size: u64,
    version: u64,
    operation: u64,
    address: u64,
    value: u64,
    deadline: u64,
}
const _: () = assert!(core::mem::size_of::<FutexDesc>() == 48);

/// Call 65. Wait while the word equals `expected`, using an absolute
/// monotonic deadline in nanoseconds. `None` means no deadline. A success
/// may be spurious. Callers must recheck their condition with an atomic load.
pub fn futex_wait(
    word: &core::sync::atomic::AtomicU32,
    expected: u32,
    deadline: Option<u64>,
) -> i64 {
    futex(0, word, expected, deadline.unwrap_or(u64::MAX))
}

/// Call 65. Wake at most `limit` waiters after publishing the new word value.
/// Returns the number selected, or negative errno.
pub fn futex_wake(word: &core::sync::atomic::AtomicU32, limit: u32) -> i64 {
    futex(1, word, limit, 0)
}

fn futex(operation: u64, word: &core::sync::atomic::AtomicU32, value: u32, deadline: u64) -> i64 {
    let desc = FutexDesc {
        size: core::mem::size_of::<FutexDesc>() as u64,
        version: 1,
        operation,
        address: word.as_ptr() as u64,
        value: u64::from(value),
        deadline,
    };
    // SAFETY: both the descriptor and borrowed atomic word outlive the call.
    unsafe { raw(65, &desc as *const FutexDesc as u64, 0, 0) }
}

pub const PROT_NONE: u64 = 0;
pub const PROT_READ: u64 = 1;
pub const PROT_WRITE: u64 = 2;
pub const PROT_EXEC: u64 = 4;
pub const MS_SYNC: u64 = 4;
pub const MAP_SHARED: u64 = 1;
pub const MAP_PRIVATE: u64 = 2;
pub const MAP_ANONYMOUS: u64 = 0x20;
pub const MAP_FIXED_NOREPLACE: u64 = 0x100000;
pub const SEAL_RELRO: u64 = 1;
pub const AT_GULTALL_STARTUP: u64 = 0x504f0001;
pub const AT_GULTALL_EXEC_BIAS: u64 = 0x504f0002;

#[repr(C)]
pub struct DynamicStartup {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub native_startup: u64,
    pub main_fs: u64,
    pub main_inode: u64,
    pub interpreter_fs: u64,
    pub interpreter_inode: u64,
    pub stack_base: u64,
    pub stack_bytes: u64,
}

#[repr(C)]
pub struct ImageMapResult {
    pub size: u64,
    pub version: u64,
    pub base: u64,
    pub span_bytes: u64,
    pub load_bias: u64,
    pub phdr: u64,
    pub phnum: u64,
    pub phent: u64,
    pub fs_instance: u64,
    pub inode: u64,
    pub path: u64,
    pub path_capacity: u64,
    pub path_bytes: u64,
}

/// Call 60. Returns the mapping base or negative errno. Offset is a
/// page-aligned byte count. The mapping survives closing the handle. Shared
/// READ|WRITE needs a read/write native ext4 handle. Unsupported backends
/// return EOPNOTSUPP (-95). Mapping past EOF does not grow the file.
/// Shared access to whole pages past current EOF faults even after shrink.
///
/// # Safety
/// Check the signed return before using it as a pointer. Coordinate all
/// mapped accesses with unmap and conflicting accesses by other users of
/// the file. Obey the validity and bounds requirements
/// of each access. Pages beyond EOF, unreadable pages and exhausted backing
/// can terminate the process. See docs/SYSCALLS.md.
pub unsafe fn mmap(
    address: u64,
    length: u64,
    prot: u64,
    mode: u64,
    handle: u64,
    offset: u64,
) -> i64 {
    let result: u64;
    // SAFETY: the caller upholds the mapping contract. Flags and memory have
    // the same compiler clobbers as raw().
    unsafe {
        core::arch::asm!(
            "syscall",
            inlateout("rax") 60u64 => result,
            in("rdi") address, in("rsi") length, in("rdx") prot,
            in("r10") mode, in("r8") handle, in("r9") offset,
            lateout("rcx") _, lateout("r11") _,
        );
    }
    result as i64
}

/// Change current VM protections and optionally seal an image's RELRO.
/// Length rounding overflow returns EOVERFLOW.
///
/// # Safety
/// Coordinate all accesses whose permissions may be revoked.
pub unsafe fn mprotect(base: u64, length: u64, prot: u64, flags: u64) -> i64 {
    let result: u64;
    // SAFETY: the caller coordinates access and reuse of the range.
    unsafe {
        core::arch::asm!(
            "syscall", inlateout("rax") 69u64 => result,
            in("rdi") base, in("rsi") length, in("rdx") prot, in("r10") flags,
            lateout("rcx") _, lateout("r11") _,
        );
    }
    result as i64
}

/// Admit a DSO, returning zero or a negative errno. Both outputs retain
/// their bytes on error. See the Call 70 error table in docs/SYSCALLS.md.
///
/// # Safety
/// Keep both buffers writable and exclusively owned for the duration of the
/// call. They must not overlap each other or the admitted reservation.
/// Initialize size, version, path, path_capacity, and path_bytes (zero).
pub unsafe fn image_map(
    path: &[u8],
    hint: u64,
    placement: u64,
    output: &mut ImageMapResult,
) -> i64 {
    let result: u64;
    // SAFETY: the borrowed path and both output buffers outlive the call.
    unsafe {
        core::arch::asm!(
            "syscall", inlateout("rax") 70u64 => result,
            in("rdi") path.as_ptr(), in("rsi") path.len(), in("rdx") hint,
            in("r10") placement, in("r8") output, in("r9") 0u64,
            lateout("rcx") _, lateout("r11") _,
        );
    }
    result as i64
}

/// Call 61. Removes mappings or a complete runtime image reservation.
///
/// # Safety
/// The entire rounded interval must be free of live references or concurrent
/// accesses that would use the mappings after removal.
pub unsafe fn munmap(address: u64, length: u64) -> i64 {
    // SAFETY: the caller coordinates retirement of all affected mappings.
    unsafe { raw(61, address, length, 0) }
}
/// Call 74. Synchronously journal one shared mapping range. Returns zero
/// or negative errno. Address must be page aligned, and flags must be MS_SYNC.
/// Only bytes below EOF persist. Synchronize again after racing stores.
pub fn msync(address: u64, length: u64, flags: u64) -> i64 {
    // SAFETY: the kernel validates the range without dereferencing it as a user buffer.
    unsafe { raw(74, address, length, flags) }
}
/// Write the shared terminal ANSI stream; state survives calls and processes.
/// Coordinate writers, restore SGR/visibility; CAN cancels incomplete sequences.
/// For console stdout, byte 8 erases the predecessor and hosted output may block.
/// With a redirected stdout binding, this writes its ordinary bytes instead.
/// See docs/SYSCALLS.md for the framebuffer and graphical Terminal ANSI contracts.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn console_write(address: u64, length: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(0, address, length, 0) }
}
/// exit: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn exit() -> ! {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(1, 0, 0, 0) };
    // SAFETY: exit syscalls never return.
    unsafe { core::hint::unreachable_unchecked() }
}
/// reserve: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn reserve(length: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(2, length, 0, 0) }
}
/// allocate: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn allocate(base: u64, length: u64, permissions: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(3, base, length, permissions) }
}
/// Release an exact dynamic interval, including a shared surface mapping.
/// A surface mapping releases its independent pin after translations retire.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn release(base: u64, length: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(4, base, length, 0) }
}
/// allocate_demand: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn allocate_demand(base: u64, length: u64, permissions: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(5, base, length, permissions) }
}
/// thread_create: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn thread_create(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(6, descriptor, 0, 0) }
}
/// thread_exit: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn thread_exit(status: u64) -> ! {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(7, status, 0, 0) };
    // SAFETY: exit syscalls never return.
    unsafe { core::hint::unreachable_unchecked() }
}
/// thread_join: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn thread_join(handle: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(8, handle, 0, 0) }
}
/// mutex_create: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn mutex_create(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(9, descriptor, 0, 0) }
}
/// mutex_lock: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn mutex_lock(handle: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(10, handle, 0, 0) }
}
/// mutex_try_lock: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn mutex_try_lock(handle: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(11, handle, 0, 0) }
}
/// mutex_unlock: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn mutex_unlock(handle: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(12, handle, 0, 0) }
}
/// handle_close: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn handle_close(handle: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(13, handle, 0, 0) }
}

#[repr(C)]
pub struct SemaphoreDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub initial: u64,
    pub maximum: u64,
}
const _: () = assert!(core::mem::size_of::<SemaphoreDesc>() == 40);
/// semaphore_create: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn semaphore_create(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(14, descriptor, 0, 0) }
}
/// semaphore_acquire: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn semaphore_acquire(handle: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(15, handle, 0, 0) }
}
/// semaphore_release: see the syscall reference.
///
/// # Safety
/// The caller must meet this call's contract in docs/SYSCALLS.md.
pub unsafe fn semaphore_release(handle: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(16, handle, 0, 0) }
}

/// Return the calling process's boot-local identifier, shared by its threads.
pub fn process_id() -> u64 {
    // SAFETY: this call has no operands or memory effects.
    unsafe { raw(71, 0, 0, 0) as u64 }
}

/// Return the hosted PID for self (zero) or a WAIT completion, or negative errno.
pub fn hosted_pid(completion: u64) -> i64 {
    // SAFETY: scalar handle only.
    unsafe { raw(73, completion, 0, 0) }
}

/// Check native read (1), write (2), and execute (4) permission on a path.
/// Mask zero checks lookup alone. Returns zero or negative errno and grants
/// no handle. A byte count above `isize::MAX` returns EOVERFLOW.
///
/// # Safety
/// Keep the counted, non-NUL path readable and synchronize edits through return.
pub unsafe fn fs_access(path: u64, bytes: u64, mask: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(72, path, bytes, mask) }
}

/// Fixed-width IPC/startup layout; see docs/SYSCALLS.md.
#[repr(C)]
pub struct Startup {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub argc: u64,
    pub argv: u64,
    pub grant_count: u64,
    pub grants: u64,
    pub reserved: u64,
}
const _: () = assert!(core::mem::size_of::<Startup>() == 64);
#[repr(C)]
pub struct StartupGrant {
    pub handle: u64,
    pub kind: u64,
    pub rights: u64,
}
impl Startup {
    /// # Safety
    /// Startup metadata and array must be kernel-provided, live and unmodified.
    pub unsafe fn grant(&self, index: u64) -> u64 {
        if index >= self.grant_count {
            return 0;
        }
        // SAFETY: caller guarantees live kernel-provided metadata; index is bounded.
        unsafe { (*(self.grants as *const StartupGrant).add(index as usize)).handle }
    }
}
/// Startup record with a process-owned environment.
#[repr(C)]
pub struct StartupEnvironment {
    pub base: Startup,
    pub environment_count: u64,
    pub envp: u64,
}
impl Startup {
    /// Validate and access the environment in a kernel startup mapping.
    /// # Safety
    /// The complete kernel-provided record and its arrays must be live, resident
    /// and unmodified. Unknown headers are rejected without reading the extension.
    pub unsafe fn environment(&self) -> Result<&[u64], i64> {
        if self.flags != 0 || self.reserved != 0 {
            return Err(-22);
        }
        match (self.size, self.version) {
            (80, 3) | (96, 4) => {
                // SAFETY: validated extended header; caller pins complete record.
                let s = unsafe { &*(self as *const Self as *const StartupEnvironment) };
                let n = usize::try_from(s.environment_count).map_err(|_| -22)?;
                if n >= isize::MAX as usize / 8 || s.envp == 0 {
                    return Err(-22);
                }
                // SAFETY: caller pins the kernel-provided pointer array.
                let entries = unsafe { core::slice::from_raw_parts(s.envp as *const u64, n + 1) };
                if entries[n] != 0 {
                    return Err(-22);
                }
                Ok(&entries[..n])
            }
            _ => Err(-22),
        }
    }
}
pub const PIPE_READ: u64 = 15;
pub const PIPE_WRITE: u64 = 16;
pub const STREAM_INHERIT: u64 = u64::MAX;
pub const STREAM_INHERIT_IF_AVAILABLE: u64 = u64::MAX - 1;

#[repr(C)]
#[derive(Default)]
pub struct PipeEnds {
    pub read: u64,
    pub write: u64,
}

/// # Safety
/// The output must remain resident, exclusively writable, and mapped until
/// return. On success both returned directional handles belong to the caller.
pub unsafe fn pipe_create(ends: &mut PipeEnds) -> i64 {
    // SAFETY: the caller supplies the resident output interval.
    unsafe { raw(51, ends as *mut _ as u64, 0, 0) }
}

/// Transfer bytes on stream 0 (read), 1 or 2 (write). Pipes can return a short
/// transfer. A drained pipe returns EOF, and a pipe without readers returns EPIPE.
/// Console stdin requires an active input lease and returns EACCES otherwise.
/// Writes bound to native ext4 use `fs_write` staging and accepted-prefix
/// semantics. Cancellation waits for an admitted commit to finish.
/// # Safety
/// The selected buffer must be live and writable for stdin, readable otherwise.
/// Synchronize mapping changes and accesses until the synchronous call returns.
pub unsafe fn standard_io(stream: u64, buffer: u64, bytes: u64) -> i64 {
    // SAFETY: the caller supplies the mapped interval for the specified access.
    unsafe { raw(52, stream, buffer, bytes) }
}

/// Return one for console stdin and zero for a byte-oriented binding.
pub fn stdin_is_console() -> i64 {
    // SAFETY: this query has no pointer arguments.
    unsafe { raw(52, 3, 0, 0) }
}

/// Synchronize the standard input console seat using its ordinary SYNC ABI.
/// Returns EACCES if the input lease is inactive.
/// # Safety
/// The descriptor and its output entries must be writable and resident
/// through return. Synchronize access to both as for handle-based seat SYNC.
pub unsafe fn stdin_sync(desc: &mut SeatState) -> i64 {
    // SAFETY: the caller satisfies the seat SYNC buffer contract.
    unsafe { raw(52, 4, desc as *mut _ as u64, 0) }
}

pub const PROCESS_COMPLETION: u64 = 7;
pub const PROCESS_WAIT: u64 = 1;
pub const WAIT_FINITE_DEADLINE: u64 = 1;
pub const PROCESS_EXITED: u64 = 1;
pub const PROCESS_FAULTED: u64 = 2;
pub const PROCESS_OUT_OF_MEMORY: u64 = 3;
pub const PROCESS_TERMINATED: u64 = 4;
/// For PROCESS_TERMINATED, job interruption reports this detail and status 130.
pub const PROCESS_JOB_INTERRUPT: u64 = 3;
#[repr(C)]
pub struct Arg {
    pub address: u64,
    pub bytes: u64,
}
/// Call 38 version 2 produces version-3 child startup. Zero environment count is explicitly empty.
#[repr(C)]
pub struct SpawnEnvironmentDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub path: u64,
    pub path_bytes: u64,
    pub arguments: u64,
    pub argument_count: u64,
    pub grants: u64,
    pub grant_count: u64,
    pub environment: u64,
    pub environment_count: u64,
}
/// Call 38 version 7, 96 bytes. Inherit login, job and standard streams and
/// start in the opened directory.
/// A bare command is a regular no-follow direct child. Directory quarantine
/// is checked with the executable and any shebang script before publication.
#[repr(C)]
pub struct SpawnFolderDesc {
    pub base: SpawnEnvironmentDesc,
    pub directory: u64,
}
const _: () = assert!(size_of::<SpawnFolderDesc>() == 96);
const _: () = assert!(
    core::mem::size_of::<SpawnEnvironmentDesc>() == 88
        && core::mem::size_of::<StartupEnvironment>() == 80
);
#[repr(C)]
pub struct WaitDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub handles: u64,
    pub count: u64,
    pub deadline_ns: u64,
    pub result: u64,
    pub reserved: u64,
}
#[repr(C)]
#[derive(Default)]
pub struct WaitResult {
    pub size: u64,
    pub version: u64,
    pub index: u64,
    pub process_id: u64,
    pub kind: u64,
    pub status: u64,
    pub detail: u64,
    pub reserved: u64,
}
const _: () = assert!(
    core::mem::size_of::<WaitDesc>() == 64
        && core::mem::size_of::<WaitResult>() == 64
        && core::mem::size_of::<StartupGrant>() == 24
);
/// Snapshot-capable images can fault in private pages after publication.
/// Allocation failure in a userspace page fault reports
/// PROCESS_OUT_OF_MEMORY to process_wait. A failed ext4 page read reports
/// PROCESS_FAULTED with vector 14.
/// Virtio-fs executables are staged eagerly and may reflect concurrent host
/// writes. Validation and mapping use those same private bytes. A short
/// virtio-fs transfer or disk/transport read failure returns EIO before
/// publishing a child. A shebang can name one absolute native ELF interpreter
/// and one optional literal argument. Child argv becomes the interpreter,
/// optional argument, original path and original argv tail. The interpreter
/// reopens that path with the child's ordinary filesystem authority.
/// Malformed ELF, malformed directives and a second shebang return ENOEXEC.
/// Missing interpreters return ENOENT; other lookup errors propagate.
/// Publication from a closed job returns ECANCELED, including a new job.
/// Startup export of an ENDPOINT_LOCAL_RECEIVE endpoint's RECEIVE right returns EACCES.
///
/// # Safety
/// Descriptor, counted inputs and grant lifetimes must satisfy SYSCALLS.md call 38.
pub unsafe fn process_spawn(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations from call 38.
    unsafe { raw(38, descriptor, 0, 0) }
}
/// Job interruption reports PROCESS_TERMINATED, status 130 and
/// PROCESS_JOB_INTERRUPT in detail.
/// A finite wait with count zero requires a writable result but allocates no
/// wait backing.
/// # Safety
/// Descriptor/inputs/output must satisfy SYSCALLS.md call 39, including VM races.
pub unsafe fn process_wait(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations from call 39.
    unsafe { raw(39, descriptor, 0, 0) }
}
pub const POWER_SHUTDOWN: u64 = 1;
pub const POWER_REBOOT: u64 = 2;
pub const POWER_REMOUNT_ROOT: u64 = 3;

/// Request a local power transition with an eligible login or recovery grant.
/// A native foreground command from the protected recovery shell can request
/// only the action assigned at launch.
/// On installed systems, an admitted delegated Administrator is eligible
/// while direct Administrator sign-in is disabled. The verified sign-in
/// greeter is also eligible.
/// An unlock greeter receives EACCES. Refusal and failed preflight return a
/// negative errno. Mapped writeback can return ENOSPC (-28) for missing blocks
/// or E2BIG (-7) for journal capacity, leaving the session usable. After
/// services retire, final mapped flush failure emits diagnostics and halts.
pub fn local_power_request(action: u64) -> i64 {
    // SAFETY: the local power ABI takes immediate values only.
    unsafe { raw(54, 1, action, 0) }
}

/// Request the same authorized action even if volume preflight reports EIO.
/// ENOSPC and E2BIG still return to the requester. After service retirement,
/// final mapped flush failure emits diagnostics and proceeds to firmware.
/// Recent writes to failed volumes may be lost.
pub fn local_power_force(action: u64) -> i64 {
    // SAFETY: the local power ABI takes immediate values only.
    unsafe { raw(54, 5, action, 0) }
}

/// Bootstrap init waits for a queued local request and serves it separately.
pub fn local_power_wait() -> i64 {
    // SAFETY: the local power ABI takes immediate values only.
    unsafe { raw(54, 2, 0, 0) }
}

pub fn local_power_serve() -> i64 {
    // SAFETY: the local power ABI takes immediate values only.
    unsafe { raw(54, 3, 0, 0) }
}

/// The verified desktop closes its current login at the admission boundary.
pub fn local_logout() -> i64 {
    // SAFETY: the local power ABI takes immediate values only.
    unsafe { raw(54, 4, 0, 0) }
}

/// Call 47 takes POWER_REMOUNT_ROOT in RDI and returns signed RAX, zero on
/// success. RSI/RDX are ignored and standard syscall clobbers apply.
/// Live bootstrap init and an active brokered caller with an unused
/// remount grant are eligible.
/// Ineligible callers, including a child with a consumed grant, get EACCES
/// before action validation. Eligible callers with another selector get EINVAL.
/// A valid brokered attempt consumes the grant before storage I/O. Use
/// local_power_request for shutdown and reboot.
pub fn power_transition(action: u64) -> i64 {
    // SAFETY: immediate action word. The kernel verifies the caller's authority.
    unsafe { raw(47, action, 0, 0) }
}

// The approved layout has one boot disk and at most one separate data disk.
#[repr(C)]
pub struct InstallReviewDisk {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub disk: u64,
    pub revision: u64,
    pub plan: u64,
}

#[repr(C)]
pub struct InstallReviewDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub reinstall: u64,
    pub count: u64,
    pub disks: u64,
}

/// # Safety
/// The descriptor, disk records, their referenced plans and GPT tables
/// must remain resident and readable throughout the snapshot.
pub unsafe fn install_review_submit(desc: &InstallReviewDesc) -> i64 {
    // SAFETY: forwarded counted input obligation.
    unsafe { raw(59, 0, desc as *const _ as u64, 0) }
}

/// Confirm the immutable plan owned by this installer process.
pub fn install_review_confirm(review: u64) -> i64 {
    // SAFETY: the ID and required confirmation word are immediate.
    unsafe { raw(59, 3, review, 1) }
}

pub fn install_review_abort(review: u64) -> i64 {
    // SAFETY: immediate plan ID and zero reserved word.
    unsafe { raw(59, 5, review, 0) }
}

pub fn monotonic_time() -> u64 {
    // SAFETY: call 40 has no pointer or lifetime obligations and no error return.
    unsafe { raw(40, 0, 0, 0) as u64 }
}
/// Terminate the current process with a normal status code.
pub fn exit_status(code: u32) -> ! {
    // SAFETY: any status is permitted; process_exit never returns.
    unsafe {
        raw(1, code as u64, 0, 0);
        core::hint::unreachable_unchecked()
    }
}

pub const ENDPOINT_SENSITIVE: u64 = 1;

/// Version 1 byte endpoint. ENDPOINT_SENSITIVE clears kernel payload copies
/// and limits each message slot to one page.
#[repr(C)]
pub struct EndpointDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub slots: u64,
    pub maximum: u64,
}
const _: () = assert!(core::mem::size_of::<EndpointDesc>() == 40);

/// Fixed-width IPC/startup layout; see docs/SYSCALLS.md.
#[repr(C)]
pub struct PublishDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub directory: u64,
    pub name: u64,
    pub name_bytes: u64,
    pub object: u64,
    pub rights: u64,
}
const _: () = assert!(core::mem::size_of::<PublishDesc>() == 64);

/// Fixed-width IPC/startup layout; see docs/SYSCALLS.md.
#[repr(C)]
pub struct OpenDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub directory: u64,
    pub name: u64,
    pub name_bytes: u64,
    pub object_type: u64,
    pub rights: u64,
}
const _: () = assert!(core::mem::size_of::<OpenDesc>() == 64);

/// Fixed-width IPC/startup layout; see docs/SYSCALLS.md.
#[repr(C)]
pub struct MessageDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub endpoint: u64,
    pub buffer: u64,
    pub bytes: u64,
}
const _: () = assert!(core::mem::size_of::<MessageDesc>() == 48);
/// Named mutex/semaphore opens reuse calls 10–12 and 15–16 without copying state.
/// Owner death terminally abandons mutexes; death does not restore permits.
pub const MUTEX: u64 = 1;
pub const SEMAPHORE: u64 = 3;
pub const OBSERVE: u64 = 1;
pub const ACQUIRE: u64 = 2;
pub const RELEASE: u64 = 4;
pub const ENDPOINT: u64 = 4;
pub const DIRECTORY: u64 = 5;
pub const SEND: u64 = 1;
pub const RECEIVE: u64 = 2;
pub const SHUTDOWN: u64 = 4;
pub const LOOKUP: u64 = 1;
pub const PUBLISH: u64 = 2;
pub const WAIT: u64 = 1;
/// Request publication unlink authority; requires directory LOOKUP|PUBLISH.
pub const OPEN_UNLINK: u64 = 2;
/// See the syscall reference for inputs, ownership and errors.
///
/// # Safety
/// Caller must satisfy docs/SYSCALLS.md, including resident writable receive
/// buffers and synchronization against concurrent VM mutations/user accesses.
pub unsafe fn endpoint_create(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw conservatively clobbers memory.
    unsafe { raw(17, descriptor, 0, 0) }
}
/// Publish exclusively, returning a rightless typed object handle with exact
/// publication/unlink authority. See the reference for inputs and errors.
/// Publishing RECEIVE on an ENDPOINT_LOCAL_RECEIVE endpoint returns EACCES.
///
/// # Safety
/// Caller must satisfy docs/SYSCALLS.md, including resident writable receive
/// buffers and synchronization against concurrent VM mutations/user accesses.
pub unsafe fn object_publish(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw conservatively clobbers memory.
    unsafe { raw(18, descriptor, 0, 0) }
}
/// Open a mutex, semaphore or endpoint with publication provenance. OPEN_UNLINK separately requests
/// unlink authority, requiring directory LOOKUP|PUBLISH. See the reference.
///
/// # Safety
/// Caller must satisfy docs/SYSCALLS.md, including resident writable receive
/// buffers and synchronization against concurrent VM mutations/user accesses.
pub unsafe fn object_open(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw conservatively clobbers memory.
    unsafe { raw(19, descriptor, 0, 0) }
}
/// Unlink this handle's exact publication without allocating. Does not close it.
///
/// # Safety
/// Caller must satisfy docs/SYSCALLS.md, including publication authority.
pub unsafe fn object_unlink(handle: u64) -> i64 {
    // SAFETY: forwarded caller obligations; no userspace pointer is accessed.
    unsafe { raw(20, handle, 0, 0) }
}
/// Byte-only send. An ENDPOINT_REQUIRE_LOCAL_REPLY destination returns EACCES.
///
/// # Safety
/// Caller must satisfy docs/SYSCALLS.md, including resident writable receive
/// buffers and synchronization against concurrent VM mutations/user accesses.
pub unsafe fn message_send(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw conservatively clobbers memory.
    unsafe { raw(21, descriptor, 0, 0) }
}
/// See the syscall reference for inputs, ownership and errors.
///
/// The full 48-byte descriptor must be resident and user-readable. Missing backing
/// returns EFAULT without population or queue changes.
/// # Safety
/// Caller must satisfy docs/SYSCALLS.md, including resident writable receive
/// buffers and synchronization against concurrent VM mutations/user accesses.
pub unsafe fn message_receive(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw conservatively clobbers memory.
    unsafe { raw(22, descriptor, 0, 0) }
}
/// See the syscall reference for inputs, ownership and errors.
///
/// # Safety
/// Caller must satisfy docs/SYSCALLS.md, including resident writable receive
/// buffers and synchronization against concurrent VM mutations/user accesses.
pub unsafe fn endpoint_shutdown(handle: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw conservatively clobbers memory.
    unsafe { raw(23, handle, 0, 0) }
}

/// Fixed-width attachment ABI; see docs/SYSCALLS.md.
#[repr(C)]
pub struct EndpointExDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub slots: u64,
    pub maximum: u64,
    pub attachments: u64,
}
const _: () = assert!(core::mem::size_of::<EndpointExDesc>() == 48);
/// Call 24 flag. The creator keeps the only RECEIVE right.
pub const ENDPOINT_LOCAL_RECEIVE: u64 = 1;
/// Call 24 flag. Requires one SEND attachment to the sender's own
/// ENDPOINT_LOCAL_RECEIVE endpoint on every call 25 send.
pub const ENDPOINT_REQUIRE_LOCAL_REPLY: u64 = 2;

/// Fixed-width attachment ABI; see docs/SYSCALLS.md.
#[repr(C)]
pub struct Attachment {
    pub handle: u64,
    pub rights: u64,
}
const _: () = assert!(core::mem::size_of::<Attachment>() == 16);

/// Fixed-width attachment ABI; see docs/SYSCALLS.md.
#[repr(C)]
pub struct SendExDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub endpoint: u64,
    pub buffer: u64,
    pub bytes: u64,
    pub attachments: u64,
    pub count: u64,
}
const _: () = assert!(core::mem::size_of::<SendExDesc>() == 64);

/// Fixed-width attachment ABI; see docs/SYSCALLS.md.
#[repr(C)]
pub struct ReceiveExDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub endpoint: u64,
    pub buffer: u64,
    pub bytes: u64,
    pub handles: u64,
    pub count: u64,
    pub result: u64,
}
const _: () = assert!(core::mem::size_of::<ReceiveExDesc>() == 72);

/// Fixed-width attachment ABI; see docs/SYSCALLS.md.
#[repr(C)]
pub struct MessageResult {
    pub bytes: u64,
    pub handles: u64,
}
const _: () = assert!(core::mem::size_of::<MessageResult>() == 16);

/// Request authenticated sender context on a bootstrap account endpoint or
/// a runasd request endpoint for its authorized receiver.
pub const RECEIVE_INCLUDE_SENDER: u64 = 1;
/// Return EAGAIN if no head message is eligible, without joining the queue.
pub const RECEIVE_NONBLOCK: u64 = 2;

/// Per-message identity snapshot supplied by the kernel to bootstrap init.
/// A zero session or process indicates an unscoped sender. Nil UUIDs
/// identify a session without a human account, such as maintenance.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MessageSender {
    pub account: u64,
    pub session: u64,
    pub effective: [u8; 16],
    pub origin: [u8; 16],
    pub process: u64,
    pub transition: u64,
    /// Bound or inherited hosted terminal instance. Zero means none.
    pub terminal: u64,
}

#[repr(C)]
#[derive(Default)]
pub struct AuthenticatedMessageResult {
    pub bytes: u64,
    pub handles: u64,
    pub sender: MessageSender,
}
const _: () = assert!(core::mem::size_of::<AuthenticatedMessageResult>() == 88);

/// Attachment operation; see docs/SYSCALLS.md for layout, ownership and errors.
///
/// # Safety
/// Uphold the reference's pointer, synchronization and aliasing rules. Receive
/// requires resident disjoint writable output ranges and a resident descriptor.
/// Check success before using returned handles; integer copies grant no authority.
pub unsafe fn endpoint_create_ex(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers arbitrary memory.
    unsafe { raw(24, descriptor, 0, 0) }
}

/// Attachment operation; see docs/SYSCALLS.md for layout, ownership and errors.
///
/// A sealed surface attachment carries exactly `SURFACE_READ` and stays
/// within the originating active login.
/// Local RECEIVE export, or a missing or ineligible required local reply, returns EACCES.
///
/// # Safety
/// Keep the descriptor, payload and attachment table readable and stable while
/// the kernel copies them. Follow the syscall reference's aliasing rules.
pub unsafe fn message_send_ex(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers arbitrary memory.
    unsafe { raw(25, descriptor, 0, 0) }
}

/// Attachment operation; see docs/SYSCALLS.md for layout, ownership and errors.
///
/// # Safety
/// Uphold the reference's pointer, synchronization and aliasing rules. Receive
/// requires resident disjoint writable output ranges and a resident descriptor.
/// With RECEIVE_INCLUDE_SENDER, result points to a writable
/// AuthenticatedMessageResult. Consume identity only after successful delivery.
/// Check success before using returned handles; integer copies grant no authority.
pub unsafe fn message_receive_ex(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers arbitrary memory.
    unsafe { raw(26, descriptor, 0, 0) }
}

// Filesystem ABI v1. Counted paths/names exclude NUL. See docs/SYSCALLS.md.
pub const FS_READ: u64 = 1;
pub const FS_WRITE: u64 = 2;
pub const FS_ENUMERATE: u64 = 4;
pub const FS_METADATA: u64 = 8;
pub const FS_TRUNCATE: u64 = 16;
pub const FS_CREATE: u64 = 1;
pub const FS_DIRECTORY: u64 = 2;
/// Retain a bare final symbolic link for metadata. A trailing separator
/// follows it and requires a directory. Incompatible with create. Without
/// FS_REGULAR, permits only METADATA and directory ENUMERATE. Combined with
/// FS_REGULAR it rejects a bare final link with EINVAL and allows regular-file
/// rights on the very inode tested by the open.
pub const FS_NOFOLLOW: u64 = 4;
/// Open a native regular file with EOF selection atomic per staged write chunk.
/// Requires WRITE. May be combined with CREATE. Writes through this handle
/// require offset zero and standard output bindings honor append mode.
pub const FS_APPEND: u64 = 8;
/// The path selects a ramfs directory. Return a private, unnamed regular file
/// with the requested rights, including WRITE. Use this flag by itself
/// with regular-file rights and no input authority.
pub const FS_TEMPORARY: u64 = 16;
/// Open an existing regular file. Combine with FS_NOFOLLOW to reject a bare
/// final symlink while opening the checked regular file in the same call.
pub const FS_REGULAR: u64 = 32;
/// Bootstrap-only read open through protected native service bindings.
/// Permits only `FS_READ`/`FS_METADATA` with no other flags or authority
/// handle; invalid flag/rights combinations return `EINVAL` (-22) before the
/// bootstrap privilege check (`EACCES`, -13).
pub const FS_PROTECTED_SERVICE: u64 = 64;
/// Require a writable journaled ext4 parent before exclusive regular-file
/// creation. Must be combined with `FS_CREATE`; incompatible with `FS_DIRECTORY`,
/// `FS_NOFOLLOW`, `FS_TEMPORARY`, `FS_REGULAR`, and `FS_PROTECTED_SERVICE`
/// (`EINVAL` (-22), checked before privilege or mount admission). Authorized
/// under parent mutation/search without requiring `FS_METADATA`; rejects
/// non-ext4 mounts with `EOPNOTSUPP` (-95) and read-only ext4 with `EROFS`
/// (-30) before creating a name.
pub const FS_STAGE: u64 = 128;
/// Atomically create a new ext4 regular file or directory with the persistent
/// `security.quarantine` mark. Must be combined with `FS_CREATE`; incompatible
/// with `FS_NOFOLLOW`, `FS_TEMPORARY`, `FS_REGULAR`, and `FS_PROTECTED_SERVICE`
/// (`EINVAL` (-22)). Rejects non-ext4 mounts with `EOPNOTSUPP` (-95) and
/// read-only ext4 with `EROFS` (-30) before publishing a name.
pub const FS_QUARANTINE: u64 = 256;
pub const FS_REMOVE_DIRECTORY: u64 = 1;
pub const FS_FILE_KIND: u64 = 1;
pub const FS_DIRECTORY_KIND: u64 = 2;
pub const FS_SYMLINK_KIND: u64 = 4;
/// Fixed-width filesystem layout, version 1; see the syscall reference.
/// Open and create pin a file's effective private-home binding at acquisition.
/// Metadata and I/O enforce that binding for the caller, including after transfer.
#[repr(C)]
pub struct FsOpenDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub path: u64,
    pub path_bytes: u64,
    pub rights: u64,
}
const _: () = assert!(core::mem::size_of::<FsOpenDesc>() == 48);
/// Call 27 version 4. Open a direct regular child of a retained directory with
/// FS_REGULAR | FS_NOFOLLOW and only READ and/or METADATA (or zero rights).
#[repr(C)]
pub struct FsOpenChildDesc {
    pub base: FsOpenDesc,
    pub directory: u64,
}
const _: () = assert!(size_of::<FsOpenChildDesc>() == 56);

/// Open the caller's private Trash directory on the native mount retained by
/// a filesystem METADATA handle. With `provision`, create missing directories
/// where authorized. Success returns an ENUMERATE | METADATA handle.
pub fn fs_open_trash(source: u64, provision: bool) -> i64 {
    let desc = FsOpenChildDesc {
        base: FsOpenDesc {
            size: size_of::<FsOpenChildDesc>() as u64,
            version: 5,
            flags: u64::from(provision),
            path: 0,
            path_bytes: 0,
            rights: FS_ENUMERATE | FS_METADATA,
        },
        directory: source,
    };
    // SAFETY: the fixed descriptor is readable throughout; it has no pointers.
    unsafe { fs_open(&desc as *const _ as u64) }
}

/// Read the complete counted target of a no-follow symbolic-link METADATA
/// handle. Returns ERANGE if the buffer is too small and writes no partial data.
pub fn fs_read_link(handle: u64, target: &mut [u8]) -> i64 {
    fs_read_link_with_flag(handle, target, 1)
}

/// Copy at most `target.len()` bytes of a retained symbolic link's target.
/// Returns the copied byte count. No terminator is appended.
pub fn fs_read_link_prefix(handle: u64, target: &mut [u8]) -> i64 {
    fs_read_link_with_flag(handle, target, 2)
}

fn fs_read_link_with_flag(handle: u64, target: &mut [u8], flags: u64) -> i64 {
    let desc = FsIoDesc {
        size: size_of::<FsIoDesc>() as u64,
        version: 1,
        flags,
        handle,
        buffer: target.as_mut_ptr() as u64,
        bytes: target.len() as u64,
        offset: 0,
    };
    // SAFETY: descriptor and exclusively borrowed output are live and disjoint.
    unsafe { fs_read(&desc as *const _ as u64) }
}

/// Call 27 version 3, 72 bytes. CREATE uses the complete serialized
/// policy at `policy` for the new inode's access ACL, with the typed rule
/// layout of call 55.
#[repr(C)]
pub struct FsOpenAclDesc {
    pub base: FsOpenDesc,
    pub authority: u64,
    pub policy: u64,
    pub policy_bytes: u64,
}

pub const ACL_INSPECT: u64 = 1;
pub const ACL_SET_ACCESS: u64 = 2;
pub const ACL_SET_DEFAULT_FILE: u64 = 3;
pub const ACL_SET_DEFAULT_DIRECTORY: u64 = 4;
/// Atomically merge the input patch into the access policy.
pub const ACL_EDIT_ACCESS: u64 = 5;
/// Transfer ownership on the selected handle to an enabled ordinary account.
pub const ACL_TRANSFER_OWNER: u64 = 6;
pub const ACL_OWNER_NAME_MAX: usize = 32;
pub const ACL_NOFOLLOW: u64 = 1;
pub const ACL_HANDLE: u64 = 2;
/// Opt in to typed rules for inspection, replacement and patches.
pub const ACL_TYPED: u64 = 4;
/// A 4 KiB native ext4 block less its header, xattr entry and terminator.
pub const ACL_MAX_BYTES: usize = 4096 - 32 - 28 - 4;

/// Call 55 version 1. Without ACL_HANDLE, `path` and `path_bytes` specify
/// a counted NUL-free path. With ACL_HANDLE, `path` is an open filesystem
/// handle and `path_bytes` must be `0`.
/// ACL_TYPED may accompany either path mode or ACL_HANDLE for operations
/// 1–5. Inspection writes the complete native ACL value. SET reads a policy
/// and EDIT_ACCESS reads a patch with 255 for omitted masks and zero allow and
/// deny to remove a principal. A rule is UUID, allow, deny, kind (0 for tag,
/// 1 for user), and a zero byte, ordered by UUID then kind. An inspected value
/// containing users has header version 2. Without ACL_TYPED, user input is
/// invalid and inspecting or replacing a policy containing users fails with
/// EOVERFLOW (-75). Tag-only patches can still edit their fields on typed ACLs.
/// TRANSFER_OWNER requires ACL_HANDLE and reads the expected owner UUID
/// followed by the canonical account name (1 to ACL_OWNER_NAME_MAX bytes).
/// It preserves all permission masks, principal rules and directory defaults.
#[repr(C)]
pub struct FsAclDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub operation: u64,
    pub path: u64,
    pub path_bytes: u64,
    pub buffer: u64,
    pub bytes: u64,
}

const _: () = assert!(size_of::<FsOpenAclDesc>() == 72 && size_of::<FsAclDesc>() == 64);

/// # Safety
/// The descriptor, counted path and policy must remain readable through return.
pub unsafe fn fs_open_acl(desc: &FsOpenAclDesc) -> i64 {
    // SAFETY: the caller provides resident input buffers for the kernel to copy.
    unsafe { raw(27, desc as *const _ as u64, 0, 0) }
}

/// Returns the inspected byte count, zero for a successful edit, or negative
/// errno. See call 55 in docs/SYSCALLS.md for path, descriptor, cancellation
/// and policy errors.
///
/// # Safety
/// The descriptor and, for path-based calls, the counted path must remain
/// readable through return. Inspection requires a resident writable output.
/// Mutations require a readable policy or patch.
pub unsafe fn fs_acl(desc: &FsAclDesc) -> i64 {
    // SAFETY: the caller supplies valid input and output buffers for the selected operation.
    unsafe { raw(55, desc as *const _ as u64, 0, 0) }
}

pub const QUARANTINE_QUERY: u64 = 1;
pub const QUARANTINE_SET: u64 = 2;
pub const QUARANTINE_CLEAR: u64 = 3;
pub const QUARANTINE_NOFOLLOW: u64 = 1;
pub const QUARANTINE_HANDLE: u64 = 2;

/// Call 62 version 1. When `flags` is `0` or `QUARANTINE_NOFOLLOW`, `target`
/// and `target_bytes` specify a counted NUL-free path. When `flags` is
/// `QUARANTINE_HANDLE`, `target` is an open filesystem handle and
/// `target_bytes` must be `0`.
#[repr(C)]
pub struct FsQuarantineDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub operation: u64,
    pub target: u64,
    pub target_bytes: u64,
}

const _: () = assert!(size_of::<FsQuarantineDesc>() == 48);

/// Query, set, or clear the persistent ext4 `security.quarantine` mark.
/// `QUARANTINE_QUERY` returns `0` (unmarked), `1` (marked), or negative errno.
/// `QUARANTINE_SET` and `QUARANTINE_CLEAR` return `0` on success, including
/// repeated authorized mutations. See call 62 in `docs/SYSCALLS.md`.
///
/// # Safety
/// The descriptor and, for path-based calls, the counted path must remain
/// readable through return.
pub unsafe fn fs_quarantine(desc: &FsQuarantineDesc) -> i64 {
    // SAFETY: the caller provides a resident descriptor and valid path if path-based.
    unsafe { raw(62, desc as *const _ as u64, 0, 0) }
}

/// Fixed-width filesystem layout, version 1; see the syscall reference.
#[repr(C)]
pub struct FsPathDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub path: u64,
    pub path_bytes: u64,
}
/// Call 36 version 2. Write the absolute counted name of an opened directory.
#[repr(C)]
pub struct FsDirectoryPathDesc {
    pub base: FsBufferDesc,
    pub directory: u64,
}
const _: () = assert!(size_of::<FsDirectoryPathDesc>() == 48);
const _: () = assert!(core::mem::size_of::<FsPathDesc>() == 40);
/// Conditional removal layout, version 2; see the syscall reference.
#[repr(C)]
pub struct FsRemoveExpectedDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub path: u64,
    pub path_bytes: u64,
    pub expected_instance: u64,
    pub expected_inode: u64,
}
const _: () = assert!(core::mem::size_of::<FsRemoveExpectedDesc>() == 56);
/// Handle-pinned conditional removal layout, version 3; see the syscall reference.
#[repr(C)]
pub struct FsRemoveHandleDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub path: u64,
    pub path_bytes: u64,
    pub handle: u64,
}
const _: () = assert!(core::mem::size_of::<FsRemoveHandleDesc>() == 48);
/// Fixed-width filesystem layout, version 1; see the syscall reference.
#[repr(C)]
pub struct FsIoDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub handle: u64,
    pub buffer: u64,
    pub bytes: u64,
    pub offset: u64,
}
const _: () = assert!(core::mem::size_of::<FsIoDesc>() == 56);
/// Versions 1–3, 5, and 6 share the 40-byte descriptor layout. Version 2
/// appends output flags, version 3 appends signed Unix UTC timestamps,
/// version 5 appends advisory permissions, and version 6 writes 24-byte
/// `FsContentRevision`.
#[repr(C)]
pub struct FsMetadataDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub handle: u64,
    pub output: u64,
}
const _: () = assert!(core::mem::size_of::<FsMetadataDesc>() == 40);
/// Versions 1 and 2 share the descriptor layout. Version 2 appends output flags.
#[repr(C)]
pub struct FsEnumerateDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub handle: u64,
    pub cookie: u64,
    pub buffer: u64,
    pub capacity: u64,
    pub result: u64,
}
const _: () = assert!(core::mem::size_of::<FsEnumerateDesc>() == 64);
/// Fixed-width filesystem layout, version 1; see the syscall reference.
#[repr(C)]
pub struct FsTruncateDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub handle: u64,
    pub bytes: u64,
}
const _: () = assert!(core::mem::size_of::<FsTruncateDesc>() == 40);
/// Fixed-width filesystem layout, version 1; see the syscall reference.
#[repr(C)]
pub struct FsBufferDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub buffer: u64,
    pub capacity: u64,
}
const _: () = assert!(core::mem::size_of::<FsBufferDesc>() == 40);
/// Fixed-width filesystem layout, version 1; see the syscall reference.
#[repr(C)]
pub struct FsMetadata {
    pub instance: u64,
    pub inode: u64,
    pub kind: u64,
    pub bytes: u64,
}
const _: () = assert!(core::mem::size_of::<FsMetadata>() == 32);
/// Fixed-width filesystem layout, version 1; see the syscall reference.
#[repr(C)]
pub struct FsEntry {
    pub inode: u64,
    pub kind: u64,
    pub name_bytes: u64,
    pub next_cookie: u64,
}
const _: () = assert!(core::mem::size_of::<FsEntry>() == 32);

/// Advisory regular-file marker in version-2 stat and enumeration results.
pub const FS_EXECUTABLE_HINT: u64 = 1;

/// Call 27's opt-in flag for kernel-owned regular-file and directory cursors.
/// V3 requires exclusive FS_CREATE and an explicit creation ACL.
/// Writable v1 files may also use FS_SYNC.
pub const FS_HOSTED_CURSOR: u64 = 512;
/// Call 27 v1 or hosted v6. Follow links and create a missing regular-file
/// leaf exclusively under its resolved parent, or open the existing file.
/// Permits native APPEND or HOSTED_CURSOR under their usual rules.
/// Writable v1 opens may also use FS_SYNC with either permitted cursor mode.
/// Rejects other flags and CONTROL. Truncation requires a separate call.
pub const FS_CREATE_OR_OPEN: u64 = 1024;
/// Call 27 v1 regular-file open. Complete native ext4 writes durably.
/// Requires WRITE and rejects DIRECTORY and CONTROL.
pub const FS_SYNC: u64 = 2048;
/// Call 29/30 flag for transferring through a shared open cursor.
pub const FS_IO_CURSOR: u64 = 4;

/// An explicit source for a hosted descriptor in call 38 version 8.
#[repr(C)]
pub struct SpawnFd {
    pub fd: u64,
    pub parent_handle: u64,
}

/// A child-local startup descriptor record reported by call 67.
#[repr(C)]
pub struct StartupFd {
    pub fd: u64,
    pub child_handle: u64,
    pub kind: u64,
    pub rights: u64,
}

/// Call 67. Capture an owned handle to the current native standard stream,
/// retaining `FS_METADATA` when the backing regular-file binding carried it.
pub fn hosted_capture_stream(stream: u64) -> i64 {
    // SAFETY: the ABI takes only an index and returns an owned numeric handle.
    unsafe { raw(67, 0, stream, 0) }
}

/// Call 67. Change or query the kernel-owned cursor. Returns position or errno.
/// `whence == 2` (`SEEK_END`) requires `FS_METADATA` on both direct and
/// captured regular-file handles.
pub fn hosted_seek(handle: u64, offset: i64, whence: u64) -> i64 {
    let desc = [32u64, 1, offset as u64, whence];
    // SAFETY: the fixed descriptor only contains scalars and remains readable.
    unsafe { raw(67, 1, handle, desc.as_ptr() as u64) }
}

/// Call 67. Query count or copy the descriptor startup records. An output
/// slice must be resident and is written only on success.
pub fn hosted_startup_fds(output: Option<&mut [StartupFd]>) -> i64 {
    let (address, count) = output.map_or((0, 0), |out| (out.as_mut_ptr() as u64, out.len() as u64));
    // SAFETY: output, when given, is exclusively borrowed until return.
    unsafe { raw(67, 2, address, count) }
}

/// Call 67. Return the captured binding kind (1 regular, 2 pipe, 3 console).
pub fn hosted_stream_kind(handle: u64) -> i64 {
    // SAFETY: only scalar arguments are passed.
    unsafe { raw(67, 3, handle, 0) }
}

/// Call 67. Relinquish the caller's legacy standard bindings. Explicit
/// handles retain their normal lifetime and native implicit access ends.
pub fn hosted_release_standard() -> i64 {
    // SAFETY: this operation uses no caller memory.
    unsafe { raw(67, 4, 0, 0) }
}

/// Call 67. Derive a read-only endpoint from a captured input binding.
/// The caller owns and closes the result. Reads recheck the original lease.
pub fn hosted_console_input(handle: u64) -> i64 {
    // SAFETY: only scalar handle and operation values are passed.
    unsafe { raw(67, 5, handle, 0) }
}

#[repr(C)]
pub struct FsMetadataV2 {
    pub base: FsMetadata,
    pub flags: u64,
}
const _: () = assert!(core::mem::size_of::<FsMetadataV2>() == 40);

/// Version 3 stat result. Timestamps are signed Unix UTC seconds. i64::MIN
/// indicates that the backend has no value for that field.
#[repr(C)]
pub struct FsMetadataV3 {
    pub base: FsMetadataV2,
    pub created: i64,
    pub modified: i64,
    pub accessed: i64,
}
const _: () = assert!(core::mem::size_of::<FsMetadataV3>() == 64);

/// Version 5 stat result. Permissions project native ACL owner and world RWX.
/// Subsecond fields are nanoseconds corresponding to the base seconds.
#[repr(C)]
pub struct FsMetadataV5 {
    pub base: FsMetadataV3,
    pub permissions: u64,
    pub created_ns: u64,
    pub modified_ns: u64,
    pub accessed_ns: u64,
}
const _: () = assert!(core::mem::size_of::<FsMetadataV5>() == 96);

/// Version 6 stat result. Compare while keeping the previous file open.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FsContentRevision {
    pub instance: u64,
    pub inode: u64,
    pub revision: u64,
}
const _: () = assert!(core::mem::size_of::<FsContentRevision>() == 24);

pub const FS_TIMES_NOFOLLOW: u64 = 1;
pub const FS_TIMES_HANDLE: u64 = 2;
pub const FS_TIME_NOW: u64 = u64::MAX;
pub const FS_TIME_OMIT: u64 = u64::MAX - 1;

#[repr(C)]
pub struct FsSetTimesDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub base_handle: u64,
    pub path: u64,
    pub path_bytes: u64,
    pub atime_seconds: i64,
    pub atime_ns: u64,
    pub mtime_seconds: i64,
    pub mtime_ns: u64,
}
const _: () = assert!(core::mem::size_of::<FsSetTimesDesc>() == 80);

/// Call 66. Update selected timestamps on a path, an open filesystem handle
/// with `FS_METADATA`, or a captured regular-file `HOSTED_STREAM` handle with
/// `FS_METADATA`.
/// Returns zero or negative errno (`-EINVAL` for reserved `i64::MIN` explicit
/// seconds or out-of-range nanoseconds, `-EOPNOTSUPP` for pipe/console
/// `HOSTED_STREAM` bindings checked before `FS_METADATA`, `-EACCES` if
/// `FS_METADATA` or VFS authority is absent on a file handle). See the syscall
/// reference for authorization.
///
/// # Safety
/// The counted pathname, when supplied, must be readable and stable until return.
pub unsafe fn fs_set_times(desc: &FsSetTimesDesc) -> i64 {
    // SAFETY: the descriptor is borrowed and the caller supplies the path lifetime.
    unsafe { raw(66, core::ptr::from_ref(desc) as u64, 0, 0) }
}

#[repr(C)]
pub struct FsEntryV2 {
    pub base: FsEntry,
    pub flags: u64,
}
const _: () = assert!(core::mem::size_of::<FsEntryV2>() == 40);
/// Filesystem operation; see docs/SYSCALLS.md for fields, results and errors.
///
/// # Safety
/// The descriptor and counted input ranges must be readable for the call.
/// Outputs must be resident writable mappings. Synchronize concurrent user
/// accesses and mapping changes. Check the signed result before using outputs;
/// read/write may return a positive prefix after a later copy/allocation error.
/// In production, graphics streams require bootstrap init. Other processes can
/// open with METADATA alone using version 1 or version 2 with zero authority.
/// Those handles support filesystem stat and return ENOTTY for GRAPHICS_INFO.
/// Raw input devices also allow exactly METADATA without authority for
/// filesystem reporting. These handles have no input stream. Other
/// authority-free opens of input devices return EACCES.
/// Open /dev/klog with READ for a finite interval of public kernel records,
/// or /dev/klog-follow with READ to continue waiting for new records.
/// The M23 profile rejects WRITE and TRUNCATE opens with EROFS (-30).
/// The journaled M24 profile permits WRITE and TRUNCATE opens and exclusive
/// creation. M23 creation returns EROFS. Direct lookup of unsupported
/// ext4 inode kinds returns EOPNOTSUPP (-95). Ordinary lookup follows ext4
/// symbolic links, with ELOOP (-40) if more than 40 expansions are needed.
/// Ordinary callers receive EACCES for the primary `/data/state` tree.
///
/// A submitted virtio-fs create can leave a file or directory after a lost
/// reply or a valid daemon error reply. The call returns the mapped error
/// without installing a handle. On native ext4, cancellation before admission
/// leaves the namespace unchanged. An admitted create or truncate can take
/// effect if the caller exits before receiving the result.
/// For filesystem calls on virtio-fs, daemon ENFILE and EMFILE map to
/// ENOMEM (-12). Host link limits can return EMLINK (-31). A host lookup or
/// mutation name over 255 bytes returns ENAMETOOLONG (-36). Other unmapped
/// daemon errors return EIO (-5). See the reference for the full translation.
/// READ opens of sysfs hardware maps require active effective Administrator
/// authority. Process report streams bind to the opening subject.
pub unsafe fn fs_open(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers memory.
    unsafe { raw(27, descriptor, 0, 0) }
}
/// Filesystem operation; see docs/SYSCALLS.md for fields, results and errors.
///
/// # Safety
/// The descriptor and counted input ranges must be readable for the call.
/// Outputs must be resident writable mappings. Synchronize concurrent user
/// accesses and mapping changes. Check the signed result before using outputs;
/// read/write may return a positive prefix after a later copy/allocation error.
/// Journaled ext4 and virtio-fs support directory creation. M23 returns
/// EROFS (-30). A submitted virtio-fs mkdir can leave a directory after a
/// lost reply or a valid daemon error reply. An admitted ext4 mkdir can take
/// effect if the caller exits before receiving the result.
pub unsafe fn fs_mkdir(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers memory.
    unsafe { raw(28, descriptor, 0, 0) }
}
/// Filesystem operation; see docs/SYSCALLS.md for fields, results and errors.
///
/// # Safety
/// The descriptor and counted input ranges must be readable for the call.
/// Outputs must be resident writable mappings. Synchronize concurrent user
/// accesses and mapping changes. Check the signed result before using outputs;
/// read/write may return a positive prefix after a later copy/allocation error.
/// Kernel log reads use offset zero. A short read may split a timestamped
/// line. EOVERFLOW advances past evicted records. /dev/klog ends at its captured
/// boundary. /dev/klog-follow sleeps at the current end until a record is
/// published or the task is cancelled (ECANCELED).
/// Sysfs reports require offset zero and retain staged bytes on EFAULT.
/// Hardware-map and process streams recheck the reading subject (EACCES).
/// Ext4 and virtio-fs reads can sleep before revalidating output. EIO (-5) and EFAULT
/// (-14) are returned before delivery. A later error returns the delivered prefix.
/// A legacy ext4 indirect mapping returns EOPNOTSUPP (-95).
pub unsafe fn fs_read(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers memory.
    unsafe { raw(29, descriptor, 0, 0) }
}
/// Filesystem operation; see docs/SYSCALLS.md for fields, results and errors.
///
/// # Safety
/// The descriptor and counted input ranges must be readable for the call.
/// Outputs must be resident writable mappings. Synchronize concurrent user
/// accesses and mapping changes. Check the signed result before using outputs;
/// read/write may return a positive prefix after a later copy/allocation error.
/// Native ext4 reports the accepted prefix, visible across opens. FS_SYNC or
/// fsync requests durability. Staging and temporary files opened through
/// call 27 also complete writes durably. A subsequent cancellation or input
/// fault may leave a positive prefix. User input is staged in 512-byte units.
/// Native ext4 writes and append to a leased executable return ETXTBSY (-26)
/// before progress, including through an already-open handle.
/// Extension and append update live shared mappings and zero-fill gaps.
/// Allocation can fail with ENOSPC (-28). Immutable, append-only and legacy
/// indirect files return EOPNOTSUPP (-95). A failed transaction can return EIO
/// and require recovery.
/// Virtio-fs reports the daemon-confirmed prefix. Unanswered requests may
/// have changed the host. Close does not perform a host fsync. Host access
/// and file-size failures can return EACCES (-13) and EFBIG (-27).
pub unsafe fn fs_write(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers memory.
    unsafe { raw(30, descriptor, 0, 0) }
}

/// Wait for native filesystem data and metadata durability. Recovery can
/// use the committed journal before home checkpointing completes. Requires
/// WRITE or METADATA on a file, or METADATA on a directory. Includes shared
/// mapped changes captured for writeback. ENOMEM preserves data for retry.
/// ENOSPC (-28) can occur on dirty sparse pages. Mapped updates beyond journal
/// transaction capacity return E2BIG (-7). EIO includes delayed writeback
/// failures. See call 68.
pub fn fsync(handle: u64) -> i64 {
    // SAFETY: call 68 takes an integer handle and borrows no userspace memory.
    unsafe { raw(68, handle, 0, 0) }
}
/// Return retained filesystem metadata, a native content revision (version 6),
/// or sample, wait for, or cancel a directory notification using
/// FsDirectoryWatchDesc (version 4).
///
/// # Safety
/// The descriptor must be readable and the output must be resident and
/// writable for FsMetadata (version 1, 32 bytes), FsMetadataV2 (version 2,
/// 40 bytes), FsMetadataV3 (version 3, 64 bytes), one u64 generation
/// (version 4, flags zero, 8 bytes), FsMetadataV5 (version 5, 96 bytes), or
/// FsContentRevision (version 6, flags zero, 24 bytes). Keep the descriptor
/// and output alive, resident, and synchronized until return (including across
/// a version 4 wait). Version 4 cancellation has no output. Writable ext4 and
/// virtio-fs stat can sleep before output validation. Version 6 stages the
/// revision before validating the 24-byte writable output. An ext4 writable
/// shared admission (even before first touch) or cached shared pages awaiting
/// retirement cause EBUSY. On any error
/// (including EBADF -9, EACCES -13, EFAULT -14, EBUSY -16, EINVAL -22,
/// EOVERFLOW -75, EOPNOTSUPP -95, or ECANCELED -125), the output is left
/// unchanged. ENOMEM (-12) or EIO (-5) also leaves the output unchanged. Check
/// the signed result before using the output.
pub unsafe fn fs_stat(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers memory.
    unsafe { raw(31, descriptor, 0, 0) }
}
/// Filesystem operation; see docs/SYSCALLS.md for fields, results and errors.
///
/// # Safety
/// The descriptor and counted input ranges must be readable for the call.
/// The result must fit FsEntry for version 1 or FsEntryV2 for version 2.
/// Outputs must be disjoint resident writable ranges. Synchronize concurrent
/// user accesses and mapping changes. Check the signed result before using outputs.
/// Ext4 stages the result before validating both resident writable ranges.
/// EFAULT and ERANGE leave both untouched. EOF still validates both outputs.
/// Ext4 symbolic links report FS_SYMLINK_KIND and their own inode.
/// Enumeration skips unsupported inode kinds. Virtio-fs stages output like
/// ext4. Cookies greater than 2 are local to their open description and are
/// published only after both outputs are delivered.
pub unsafe fn fs_enumerate(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers memory.
    unsafe { raw(32, descriptor, 0, 0) }
}
/// Filesystem operation; see docs/SYSCALLS.md for fields, results and errors.
///
/// # Safety
/// The descriptor and counted input ranges must be readable for the call.
/// Outputs must be resident writable mappings. Synchronize concurrent user
/// accesses and mapping changes. Check the signed result before using outputs;
/// read/write may return a positive prefix after a later copy/allocation error.
/// Ext4 grows sparsely and reclaims blocks on shrink. Large shrinks use
/// persistent reaping. An admitted shrink finishes required reaping before
/// honoring cancellation. Media failure can require reboot recovery.
/// Truncation of a leased ext4 executable returns ETXTBSY (-26).
/// Shrink revokes affected shared translations and discards bytes beyond
/// committed EOF. Growth zero-fills newly exposed bytes.
/// Virtio-fs truncation uses the host size range and permissions. A lost
/// reply can return EIO with an unknown host outcome.
pub unsafe fn fs_truncate(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers memory.
    unsafe { raw(33, descriptor, 0, 0) }
}
#[repr(C)]
pub struct FsRenameDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub old_path: u64,
    pub old_path_bytes: u64,
    pub new_path: u64,
    pub new_path_bytes: u64,
}
const _: () = assert!(core::mem::size_of::<FsRenameDesc>() == 56);
/// Version 2 fs_rename descriptor binding source and/or destination identity
/// and optional atomic destination-ACL preservation under the ext4 namespace
/// writer lock.
#[repr(C)]
pub struct FsRenameExpectedDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub old_path: u64,
    pub old_path_bytes: u64,
    pub new_path: u64,
    pub new_path_bytes: u64,
    pub expected_source_instance: u64,
    pub expected_source_inode: u64,
    pub expected_dest_instance: u64,
    pub expected_dest_inode: u64,
}
const _: () = assert!(core::mem::size_of::<FsRenameExpectedDesc>() == 88);
pub const FS_RENAME_SOURCE_DIRECTORY: u64 = 1;
pub const FS_RENAME_NO_REPLACE: u64 = 2;
pub const FS_RENAME_MATCH_SOURCE: u64 = 4;
pub const FS_RENAME_MATCH_DEST: u64 = 8;
pub const FS_RENAME_PRESERVE_DEST_ACL: u64 = 16;

/// Atomically rename or replace a name in one writable ext4 or virtio-fs mount.
/// Version 1 takes a 56-byte `FsRenameDesc`; version 2 takes an 88-byte
/// `FsRenameExpectedDesc`.
/// `FS_RENAME_SOURCE_DIRECTORY` checks the source entry itself at commit on
/// ext4 (ENOTDIR for other kinds). `FS_RENAME_NO_REPLACE` returns EEXIST (-17)
/// if `new_path` already exists and cannot be combined with
/// `FS_RENAME_MATCH_DEST` or `FS_RENAME_PRESERVE_DEST_ACL` (EINVAL). Version 2
/// adds `FS_RENAME_MATCH_SOURCE`, `FS_RENAME_MATCH_DEST`, and
/// `FS_RENAME_PRESERVE_DEST_ACL` (EINVAL on version 1); unused expected fields
/// must be zero (EINVAL). Under the ext4 namespace writer lock,
/// `FS_RENAME_MATCH_SOURCE` requires `old_path` to exist (ENOENT (-2) if
/// absent) and match `(expected_source_instance, expected_source_inode)`
/// (ESTALE (-116) if present with a different identity), and
/// `FS_RENAME_MATCH_DEST` requires `new_path` to exist and match
/// `(expected_dest_instance, expected_dest_inode)` (ESTALE (-116) if absent or
/// mismatched); callers relying on object identity across calls must keep an
/// open handle to each expected inode until `fs_rename` returns so ext4 cannot
/// reclaim and reuse its inode number. `FS_RENAME_PRESERVE_DEST_ACL` requires
/// `new_path` to exist (ESTALE). If `old_path` and `new_path` refer to the
/// same inode after `NO_REPLACE`, `MATCH_SOURCE`, `MATCH_DEST`, and
/// `PRESERVE_DEST_ACL` destination-existence checks, `fs_rename` returns 0 as
/// a no-op before checking `PRESERVE_DEST_ACL` authorization. Otherwise,
/// `FS_RENAME_PRESERVE_DEST_ACL` requires ACL-edit authority on `old_path` and
/// matching source/destination native ACL owner UUIDs (EACCES), and atomically
/// copies `new_path`'s current effective native ACL onto `old_path` in the
/// same ext4 journal transaction as the rename. Virtio-fs returns EOPNOTSUPP
/// (-95) for any version-2 descriptor (including zero flags and zero expected
/// fields) or any nonzero version-1 flag. Unknown flags or unsupported
/// versions return EOPNOTSUPP (-95); mismatched descriptor size returns EINVAL
/// (-22).
/// Local FAT32/exFAT supports SOURCE_DIRECTORY, NO_REPLACE (EEXIST even
/// for aliases) and v2 MATCH_SOURCE. Keep the source handle open through
/// the call. A different instance or changed inode returns ESTALE. The
/// worker checks the source and destination in one serialized request.
/// A busy source can return EBUSY. MATCH_DEST and PRESERVE_DEST_ACL
/// return EOPNOTSUPP on these volumes.
/// Across mounts, parent search and protected path and name checks precede
/// EXDEV. Same-mount rename requires both parents' mutation authority. A
/// sticky parent additionally requires ownership of the parent or the source
/// or replaced entry it contains. Failure returns EACCES. An authorized
/// same-mount move across a home boundary preserves the inode.
/// Both final names must be ordinary components without a trailing separator.
/// An admitted ext4 rename can take effect before a cancelled caller exits.
/// A lost virtio-fs reply can return EIO with an unknown host outcome.
/// RDI holds the descriptor address. RAX returns zero or negative errno with
/// the standard register and memory clobbers.
///
/// # Safety
/// The 56-byte version-1 or 88-byte version-2 descriptor and both counted path
/// ranges must be readable and synchronized against concurrent modification
/// for the call.
pub unsafe fn fs_rename(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers memory.
    unsafe { raw(46, descriptor, 0, 0) }
}
/// Call 31 version 4. With flags zero, a directory ENUMERATE handle
/// samples its generation (since == 0), or waits until it differs from since.
#[repr(C)]
pub struct FsDirectoryWatchDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub handle: u64,
    pub output: u64,
    pub since: u64,
}
const _: () = assert!(size_of::<FsDirectoryWatchDesc>() == 48);
/// Permanently cancel notification waits on this open, including aliases.
/// Output and since must be zero. Independent opens remain usable.
pub const FS_DIRECTORY_WATCH_CANCEL: u64 = 1;

/// Fixed-width filesystem layout, version 1; see the syscall reference.
#[repr(C)]
pub struct FsSymlinkDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub target: u64,
    pub target_bytes: u64,
    pub path: u64,
    pub path_bytes: u64,
}
const _: () = assert!(core::mem::size_of::<FsSymlinkDesc>() == 56);

/// Create an exclusive ext4 link. Returns zero or a negative errno.
/// An admitted operation can take effect before a cancelled caller exits.
///
/// # Safety
/// Keep the 56-byte version-1 descriptor and both counted input ranges readable
/// and synchronized against concurrent modification for the call. See the
/// filesystem reference for pointer requirements, limits, and failure behavior.
pub unsafe fn fs_symlink(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers memory.
    unsafe { raw(48, descriptor, 0, 0) }
}
/// Filesystem operation; see docs/SYSCALLS.md for fields, results and errors.
///
/// # Safety
/// The descriptor and counted input ranges must be readable for the call.
/// Outputs must be resident writable mappings. Synchronize concurrent user
/// accesses and mapping changes. Check the signed result before using outputs;
/// read/write may return a positive prefix after a later copy/allocation error.
/// Unlink removes the final name, including an ext4 symbolic link. Version 1
/// takes a 40-byte `FsPathDesc`. Version 2 takes a 56-byte
/// `FsRemoveExpectedDesc` and removes the entry only if its `(instance, inode)`
/// identity matches, returning ESTALE (-116) on mismatch and EOPNOTSUPP (-95)
/// on virtio-fs. Version 3 takes a 48-byte `FsRemoveHandleDesc` carrying an
/// open filesystem handle (no `FS_METADATA` right required; EBADF (-9) if
/// invalid or non-filesystem), pins that inode through the call, and extracts
/// `(expected_instance, expected_inode)` from the in-memory inode without disk
/// I/O or metadata allocation. On native ext4 and ramfs, the identity check
/// and unlink run under the parent mutation lock (and ext4 namespace writer
/// lock). On confined removable FAT volumes, versions 2 and 3 with a non-empty
/// path serialize an `f_stat` identity check and `f_unlink` inside the
/// per-volume worker; an active worker file data open on the matching node
/// (e.g. a concurrent read between FUSE `OPEN` and `RELEASE`) returns EBUSY
/// (-16), whereas an idle userspace handle does not keep a worker `FIL` open
/// (unlinking detaches the node so later I/O on that handle returns ENOENT, -2;
/// a metadata-only handle suffices to pin the node ID), and empty-path version
/// 3 returns EOPNOTSUPP (-95).
/// When `path == 0` and `path_bytes == 0` in version 3 on native ext4/ramfs,
/// the kernel unlinks the handle's own created entry directly from its pinned
/// parent directory inode without re-resolving any pathname (matching entry
/// membership identity and `(instance, inode)` and reauthorizing the parent's
/// current ACL and home binding even if the parent or an ancestor was renamed);
/// non-zero `path` with `path_bytes == 0` returns EINVAL (-22), and virtio-fs,
/// devfs, and confined FAT return EOPNOTSUPP (-95). Version-2 callers relying
/// on object identity across calls must keep an open handle to the expected
/// inode until `fs_remove` returns so ext4 cannot reclaim and reuse its on-disk
/// inode number in the interim. M23 removal returns EROFS (-30). Journaled ext4
/// reclaims an unlinked inode after the final reference. An admitted removal
/// can take effect before a cancelled caller exits. Removal in a sticky
/// directory requires ownership of the directory or entry, otherwise EACCES
/// (-13). Virtio-fs pins open inodes. A lost mutation reply can return EIO with
/// an unknown host outcome.
pub unsafe fn fs_remove(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers memory.
    unsafe { raw(34, descriptor, 0, 0) }
}
/// Filesystem operation; see docs/SYSCALLS.md for fields, results and errors.
///
/// # Safety
/// The descriptor and counted input ranges must be readable for the call.
/// Outputs must be resident writable mappings. Synchronize concurrent user
/// accesses and mapping changes. Check the signed result before using outputs;
/// read/write may return a positive prefix after a later copy/allocation error.
/// Ext4 traversal can return EIO (-5) for corrupt metadata or read failure.
/// Virtio-fs traversal can return EIO (-5) after host transport failure.
pub unsafe fn fs_chdir(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers memory.
    unsafe { raw(35, descriptor, 0, 0) }
}
/// Filesystem operation; see docs/SYSCALLS.md for fields, results and errors.
///
/// # Safety
/// The descriptor and counted input ranges must be readable for the call.
/// Outputs must be resident writable mappings. Synchronize concurrent user
/// accesses and mapping changes. Check the signed result before using outputs;
/// read/write may return a positive prefix after a later copy/allocation error.
/// Virtio-fs validates retained path bindings before validating output.
/// A missing or replaced binding of the cwd or an ancestor returns ENOENT,
/// including replacement by a symlink. Transport failure returns EIO.
pub unsafe fn fs_getcwd(descriptor: u64) -> i64 {
    // SAFETY: forwarded caller obligations; raw clobbers memory.
    unsafe { raw(36, descriptor, 0, 0) }
}

/// Call 36 version 3. Resolve `path` with native traversal rules and copy its
/// counted absolute name into resident `output`, without a NUL terminator.
/// Returns a byte count or negative errno.
pub fn fs_resolve_path(path: &[u8], output: &mut [u8]) -> i64 {
    let desc = [
        56u64,
        3,
        0,
        output.as_mut_ptr() as u64,
        output.len() as u64,
        path.as_ptr() as u64,
        path.len() as u64,
    ];
    // SAFETY: the syscall snapshots path and writes only to the exclusive output.
    unsafe { fs_getcwd(desc.as_ptr() as u64) }
}

/// Device operation authority, in addition to WRITE for mutating controls.
pub const FS_CONTROL: u64 = 32;
pub const FS_DEVICE_KIND: u64 = 3;
pub const MOCK_POST: u64 = 1;
pub const MOCK_GET_INFO: u64 = 2;
pub const DISK_INFO: u64 = 0x400;
pub const DISK_PARTITION: u64 = 0x401;
pub const DISK_REPLACE_GPT: u64 = 0x402;
pub const DISK_FORMAT_EXT4: u64 = 0x403;
pub const DISK_MOUNT: u64 = 0x404;
pub const DISK_RESCAN: u64 = 0x405;
pub const DISK_MOUNT_PATH: u64 = 0x406;
pub const DISK_MOUNT_READ_ONLY: u64 = 1;
pub const DISK_MOUNT_SESSION: u64 = 2;
pub const DISK_UNMOUNT: u64 = 0x407;
pub const DISK_QUERY_MOUNT_PATH: u64 = 0x408;
pub const DISK_CHECK: u64 = 0x409;
pub const DISK_REPAIR: u64 = 0x40a;
pub const DISK_NEXT_RECOVERY_FILE: u64 = 0x40b;
pub const DISK_RECOVER_FILE: u64 = 0x40c;
pub const DISK_GPT_BOUNDS: u64 = 0x40d;
pub const DISK_GPT_APPEND: u64 = 0x40e;
pub const DISK_GPT_TABLE: u64 = 0x40f;
pub const DISK_GPT_WRITE: u64 = 0x410;
pub const DISK_FORMAT_CAPACITY: u64 = 0x411;
pub const DISK_INSTALL_RESERVE: u64 = 0x412;
pub const DISK_INSTALL_COMMIT: u64 = 0x413;
pub const DISK_INSTALL_FORMAT: u64 = 0x414;
pub const DISK_INSTALL_RELEASE: u64 = 0x415;
pub const DISK_INSTALL_MOUNT: u64 = 0x416;
pub const DISK_INSTALL_SEAL: u64 = 0x417;
pub const DISK_INSTALL_FILE: u64 = 0x418;
pub const DISK_INSTALL_ESP_BEGIN: u64 = 0x419;
pub const DISK_INSTALL_ESP_WRITE: u64 = 0x41a;
pub const DISK_INSTALL_ESP_FLUSH: u64 = 0x41b;
pub const DISK_INSTALL_ESP_VERIFY: u64 = 0x41c;
pub const DISK_INSTALL_ESP_READ: u64 = 0x41d;
pub const DISK_FORMAT_FAT32: u64 = 0x41e;
pub const DISK_FORMAT_EXFAT: u64 = 0x41f;
pub const VOLUME_RECEIVE: u64 = 0x420;
pub const VOLUME_REPLY: u64 = 0x421;
pub const VOLUME_GEOMETRY: u64 = 0x422;
pub const VOLUME_READ: u64 = 0x423;
pub const VOLUME_WRITE: u64 = 0x424;
pub const VOLUME_FLUSH: u64 = 0x425;
/// Confined filesystem worker ioctl bounds: `VOLUME_RECEIVE` requires exactly
/// `VOLUME_MESSAGE_BYTES`, `VOLUME_REPLY` accepts `VOLUME_REPLY_MIN_BYTES`
/// through `VOLUME_MESSAGE_BYTES`, and `VOLUME_READ`/`VOLUME_WRITE` remain
/// capped at `VOLUME_SECTOR_MAX_BYTES`.
pub const VOLUME_MESSAGE_BYTES: usize = 36864;
pub const VOLUME_REPLY_MIN_BYTES: usize = 16;
pub const VOLUME_SECTOR_MAX_BYTES: usize = 4096;
/// Read a mounted partition label or probe an unmounted removable partition.
pub const DISK_QUERY_LABEL: u64 = 0x426;
pub const DISK_FORMAT_VALIDATE_LABEL: u64 = 1;
pub const INSTALL_CURRENT_GPT: u64 = 0;
pub const INSTALL_EDIT_GPT: u64 = 1;
pub const INSTALL_INITIALIZE_GPT: u64 = 2;
pub const INSTALL_INSPECT_RETAINED: u64 = 2;
pub const INSTALL_VERIFY_ACCOUNTS: u64 = 3;
pub const GPT_ENTRIES: usize = 128;
pub const CHECK_CLEAN: u64 = 0;
pub const CHECK_PENDING: u64 = 1;
pub const CHECK_DAMAGED: u64 = 2;
pub const CHECK_REPAIRED: u64 = 3;
pub const CHECK_SUPERBLOCK: u64 = 1;
pub const CHECK_JOURNAL: u64 = 2;
pub const CHECK_ALLOCATION: u64 = 3;
pub const CHECK_INODE: u64 = 4;
pub const CHECK_DIRECTORY: u64 = 5;
pub const REPAIRED_REPLAY: u64 = 1;
pub const REPAIRED_SUPERBLOCK: u64 = 2;
pub const REPAIRED_RECOVERY_FLAG: u64 = 4;
pub const REPAIRED_ORPHANS: u64 = 8;
pub const DISK_BUSY: u64 = 1;
pub const DISK_GPT: u64 = 2;
pub const DISK_MAP_UNAVAILABLE: u64 = 4;
pub const DISK_LONG_MOUNT_PATH: u64 = 8;
pub const DISK_HOTPLUG: u64 = 16;
pub const DISK_MBR: u64 = 32;
pub const DISK_WHOLE_VOLUME: u64 = 64;

#[repr(C)]
pub struct DiskRequest {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub revision: u64,
    pub cursor: u64,
    pub buffer: u64,
    pub length: u64,
}

/// Initial geometry and available resources of the native ext4 formatter.
#[repr(C)]
pub struct FormatCapacity {
    pub block_bytes: u64,
    pub blocks: u64,
    pub free_blocks: u64,
    pub free_inodes: u64,
}

const _: () = assert!(core::mem::size_of::<FormatCapacity>() == 32);

/// Confirmed GPT edit and role slots for one disk. Zero omits a role.
#[repr(C)]
pub struct InstallPlan {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub edit: u64,
    pub table: u64,
    pub esp: u64,
    pub root: u64,
    pub fresh_data: u64,
    pub retained_data: u64,
}

const _: () = assert!(core::mem::size_of::<InstallPlan>() == 72);

pub const INSTALL_MKDIR: u64 = 1;
pub const INSTALL_CREATE: u64 = 2;
pub const INSTALL_SYMLINK: u64 = 3;
pub const INSTALL_WRITE: u64 = 4;
pub const INSTALL_READ: u64 = 5;
pub const INSTALL_STAT: u64 = 6;
pub const INSTALL_READLINK: u64 = 7;
pub const INSTALL_MKDIR_OWNED: u64 = 8;

#[repr(C)]
pub struct InstallFile {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub action: u64,
    pub path: u64,
    pub path_length: u64,
    pub mode: u64,
    pub offset: u64,
    pub buffer: u64,
    pub length: u64,
}

#[derive(Default)]
#[repr(C)]
pub struct InstallStat {
    pub kind: u64,
    pub mode: u64,
    pub size: u64,
}

/// Extended INSTALL_STAT result for durable ext4 bindings.
#[derive(Default)]
#[repr(C)]
pub struct InstallBinding {
    pub stat: InstallStat,
    pub owner: u64,
    pub inode: u64,
    pub generation: u64,
}

const _: () = assert!(
    core::mem::size_of::<InstallFile>() == 80
        && core::mem::size_of::<InstallStat>() == 24
        && core::mem::size_of::<InstallBinding>() == 48
);

#[repr(C)]
pub struct DiskInfo {
    pub function: u64,
    pub blocks: u64,
    pub logical_size: u64,
    pub namespace_id: u64,
    pub revision: u64,
    pub index: u64,
    pub first: u64,
    pub flags: u64,
    pub guid: [u8; 16],
    pub kind: [u8; 16],
    pub model: [u8; 40],
    pub serial: [u8; 20],
    pub name: [u8; 32],
    pub alias: [u8; 32],
    pub mount: [u8; 260],
}

/// Inclusive usable LBA bounds, GPT entry count and start alignment in LBAs.
#[repr(C)]
pub struct GptBounds {
    pub first: u64,
    pub last: u64,
    pub entries: u64,
    pub alignment: u64,
}

/// An aligned start LBA and exact nonzero logical block count.
#[repr(C)]
pub struct GptRange {
    pub first: u64,
    pub blocks: u64,
}

/// One slot in the complete GPT table. GUIDs use on-disk byte order.
#[repr(C)]
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct GptEntry {
    pub kind: [u8; 16],
    pub id: [u8; 16],
    pub first: u64,
    pub last: u64,
    pub attributes: u64,
    pub name: [u16; 36],
}

/// 40-byte result for Check (`0x409`) and Repair (`0x40a`).
///
/// When `area` is `CHECK_JOURNAL`, `subject` is `0` if no specific journal
/// record is identified, or packs the offending 32-bit transaction sequence
/// in the high 32 bits (`subject >> 32`) and the 32-bit logical journal block
/// in the low 32 bits (`subject & 0xffff_ffff`). For allocation, inode and
/// directory areas, `subject` is the zero-based group or inode number where
/// meaningful.
#[repr(C)]
pub struct CheckInfo {
    pub status: u64,
    pub area: u64,
    pub subject: u64,
    pub actions: u64,
    pub cause: u64,
}

#[repr(C)]
pub struct RecoveryFile {
    pub inode: u64,
    pub bytes: u64,
}

/// Call 37 with the open disk or partition handle in RDI, operation in RSI,
/// and request address in RDX. RAX returns a signed result. Clobbers RCX,
/// R11, flags and memory.
///
/// # Safety
/// Request must point to readable memory with size 56, version 1 and flags zero.
/// The selected
/// query output must be resident and writable, or the counted mount path
/// readable, for its extent. Synchronize concurrent accesses and mapping
/// changes. GPT_BOUNDS writes a GptBounds record on return 1. GPT_APPEND
/// reads an array of GptRange with length in bytes and returns 0 after
/// verified publication. Both require a whole-disk handle, the Info revision
/// and cursor zero. Append requires CONTROL and an unmounted disk and may
/// partially update GPT on I/O failure. GPT_TABLE writes 128 GptEntry slots
/// to a resident writable buffer and returns 1. GPT_WRITE reads the same
/// array and returns 0 after verified publication. Both use the whole-disk
/// handle and revision. GPT_TABLE requires cursor zero. GPT_WRITE uses
/// cursor zero for editing and one for initialization. A zero PARTUUID
/// requests generation. Replace verifies the media against the published
/// map after checking the revision; a mismatch returns ESTALE before node
/// retirement. For Append, Write and Replace, GUID generation returns
/// EOPNOTSUPP if the CPU lacks RDRAND and EIO if generation fails.
/// FORMAT_CAPACITY uses whole-disk METADATA, the Info revision and the proposed
/// sector count in cursor. It returns 1 with a 32-byte resident FormatCapacity
/// without media I/O. ENOSPC means too small, EOPNOTSUPP means unsupported
/// geometry and ESTALE means the revision changed.
/// Mount path returns EACCES if covering an entry in a sticky directory
/// when the caller owns neither the directory nor the covered entry.
/// Unmount uses the CONTROL partition handle and flushes pending mapped data
/// before detach. Mapped ENOSPC (-28) and E2BIG (-7) leave the volume mounted.
/// The private installer range requires the packaged Bitblast executable
/// in an active live session. Unauthorized calls return EACCES. Installed
/// missing-data recovery also denies block CONTROL operations.
/// INSTALL_RESERVE uses whole-disk CONTROL, the Info revision, cursor zero,
/// and a readable InstallPlan (size 72, version 1, flags zero). GPT edits also
/// require a readable array of 128 entries. The other INSTALL operations use
/// the same open in the admitting process and zero request fields, except
/// INSTALL_FORMAT and INSTALL_MOUNT take a CONTROL partition handle in cursor.
/// MOUNT uses revision 0 for writing, 1 for checking a new volume, and
/// INSTALL_INSPECT_RETAINED for the reserved retained partition. Inspection
/// issues no writes or flushes. Pending restoration or replay returns EBUSY.
/// Retained inspection validates the account store in the kernel and permits
/// only sealing or releasing the mount. FILE returns EACCES on this mount.
/// Retained account errors include ENOENT, EBADMSG, EOPNOTSUPP and ESTALE.
/// INSTALL_VERIFY_ACCOUNTS validates a sealed fresh data partition with the
/// same errors and then permits readback. A different role returns EACCES.
/// A dirty journal without an ext4 recovery flag returns EIO. INSTALL_FILE
/// takes a readable InstallFile in buffer (size/length 80, version 1, flags zero) and
/// returns 0 for creation or bytes transferred. Counted paths above 256 bytes,
/// ext4 creation names above 255 bytes, and a 4096-byte non-NUL symlink target
/// return ENAMETOOLONG. Symlink targets can contain 1–4095 non-NUL bytes.
/// Output must be resident and writable. File data and ESP chunks are limited
/// to 4 KiB per call.
/// INSTALL_STAT takes a 24-byte InstallStat or 48-byte InstallBinding output.
/// INSTALL_MKDIR_OWNED creates a mode-0700 directory on the writable fresh
/// data volume. Offset is a nonzero u32 local owner ID, mode is zero, and
/// buffer names the readable 16-byte non-nil owner UUID with length 16.
/// Read-only mounts return EROFS and the writable root mount returns EACCES.
/// ESP_BEGIN uses the partition handle in cursor and image size in length.
/// ESP_WRITE/VERIFY use revision for byte offset and a readable chunk.
/// ESP_READ uses the offline ESP CONTROL handle, Info revision, logical LBA in
/// cursor and a resident writable byte-addressable output with a length in
/// whole logical sectors. Other installer stages return 0.
/// See the syscall reference for roles, exclusion and errors.
/// Check/repair use CheckInfo, and recovery
/// enumeration uses RecoveryFile. Check and enumeration require revision
/// zero. Check and repair require cursor zero. Recovery uses a u32 inode
/// cursor, a destination handle with WRITE and TRUNCATE in revision, and
/// requires buffer and length zero. Enumeration also uses a u32 cursor.
/// These operations require an unmounted Linux GPT partition. With the
/// required rights, a non-block handle returns EOPNOTSUPP and a whole disk
/// without a partition selected returns EINVAL. See the syscall reference
/// for operation fields, rights and repair or recovery failure behavior.
pub unsafe fn disk_ioctl(handle: u64, operation: u64, request: *const DiskRequest) -> i64 {
    // SAFETY: the caller satisfies the selected operation's buffer contract.
    unsafe { ioctl(handle, operation, request as u64) }
}

pub const STORAGE_MOUNT: u64 = 1;
pub const STORAGE_MEDIA: u64 = 2;
pub const MEDIA_UNKNOWN: u64 = 0;
pub const MEDIA_FIXED: u64 = 1;
pub const MEDIA_REMOVABLE: u64 = 2;
pub const STORAGE_EXT4: u64 = 1;
pub const STORAGE_RAMFS: u64 = 2;
pub const STORAGE_DEVFS: u64 = 3;
pub const STORAGE_VIRTIOFS: u64 = 4;
pub const STORAGE_EMPTY: u64 = 5;
pub const STORAGE_SYSFS: u64 = 6;

#[repr(C)]
pub struct StorageDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub handle: u64,
    pub result: u64,
    pub mount_path: u64,
    pub capacity: u64,
}

#[repr(C)]
pub struct StorageInfo {
    pub mount_id: u64,
    pub backend: u64,
    pub allocated_bytes: u64,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub path_bytes: u64,
    pub volume: [u8; 32],
    pub device: [u8; 32],
}

/// Reports allocated bytes (flags 0), mount identity and capacity
/// (`STORAGE_MOUNT` = 1), or backing media class (`STORAGE_MEDIA` = 2).
/// `STORAGE_MEDIA` writes one little-endian `u64` media class to `result`
/// instead of `StorageInfo` and requires `mount_path` and `capacity` to be
/// zero. Combined `STORAGE_MOUNT | STORAGE_MEDIA` (3) or nonzero path fields
/// in flags-0 / `STORAGE_MEDIA` modes return `EINVAL` (-22); unknown flag bits
/// or versions return `EOPNOTSUPP` (-95). Returns zero or negative errno and
/// leaves outputs untouched on failure, including `EFAULT` (-14).
/// All modes require `METADATA` on the handle and current caller authority on
/// the inode, including through a retained or transferred handle (`EACCES`).
///
/// # Safety
/// The version-1 descriptor must be readable and the output (`StorageInfo` or
/// `u64` for `STORAGE_MEDIA`) and optional counted path buffer must be
/// disjoint, resident, and writable.
pub unsafe fn storage(descriptor: u64) -> i64 {
    // SAFETY: the caller supplies the described buffers for the call.
    unsafe { raw(50, descriptor, 0, 0) }
}

#[repr(C)]
pub struct MockInfo {
    pub size: u64,
    pub version: u64,
    pub record_bytes: u64,
    pub capacity: u64,
    pub connected: u64,
}
#[repr(C)]
pub struct MockRecord {
    pub sequence: u64,
    pub value: u64,
}
/// Single-argument device control. See docs/SYSCALLS.md call 37.
///
/// # Safety
/// The operation determines whether arg is a pointer. All described input bytes
/// must be readable and outputs resident writable for the call. Synchronize
/// concurrent userspace access; ignore outputs on error. Unknown ops need no pointer.
pub unsafe fn ioctl(handle: u64, op: u64, arg: u64) -> i64 {
    // SAFETY: forwarded operation-specific pointer/lifetime obligations.
    unsafe { raw(37, handle, op, arg) }
}

pub const RAMFS_MOUNT: u64 = 0x500;
pub const RAMFS_UNMOUNT: u64 = 0x501;

#[repr(C)]
pub struct RamfsRequest {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub path: u64,
    pub length: u64,
}

/// Mount or detach ramfs using a METADATA directory handle as the path base.
///
/// # Safety
/// The counted path must remain readable while the syscall runs.
pub unsafe fn ramfs_ioctl(directory: u64, operation: u64, request: &RamfsRequest) -> i64 {
    // SAFETY: the reference pins the descriptor and the caller pins its path.
    unsafe { ioctl(directory, operation, core::ptr::from_ref(request) as u64) }
}

/// Native input ABI v1; snapshots describe observed state, which may be stale
/// following silent transport loss. A new subscription must first synchronize.
pub const INPUT_INFO: u64 = 0x100;
pub const INPUT_CAPS: u64 = 0x101;
pub const INPUT_SYNC: u64 = 0x102;
pub const INPUT_SET_LEDS: u64 = 0x103;
pub const POINTER_CAPS: u64 = 0x104;
pub const EV_REL: u16 = 2;
/// Hosted console text records. Their sequence advances on END or CANCEL.
pub const EV_PASTE: u16 = 0x101;
pub const PASTE_BEGIN: u16 = 1;
pub const PASTE_SCALAR: u16 = 2;
pub const PASTE_END: u16 = 3;
pub const PASTE_CANCEL: u16 = 4;
pub const REL_X: u16 = 0;
pub const REL_Y: u16 = 1;
pub const REL_WHEEL: u16 = 8;
pub const KEY_POWER: u16 = 116;
pub const BTN_LEFT: u16 = 0x110;
pub const LED_NUM: u64 = 1;
pub const LED_CAPS: u64 = 2;
/// InputEvent.flags on an opted-in virtual console report. When present,
/// the low two bits contain the host-provided LED_NUM/LED_CAPS state.
pub const INPUT_LOCK_STATE: u32 = 4;
pub const INPUT_KEY_BYTES: usize = 96;
pub const INPUT_CONNECTED: u64 = 1;
pub const INPUT_OBSERVED_STATE_ONLY: u64 = 2;
#[repr(C)]
pub struct InputEvent {
    pub time_ns: u64,
    pub source: u64,
    pub sequence: u64,
    pub kind: u16,
    pub code: u16,
    pub value: i32,
    pub flags: u32,
    pub modifiers: u32,
}
#[repr(C)]
pub struct InputInfo {
    pub size: u64,
    pub version: u64,
    pub source: u64,
    pub record_bytes: u64,
    pub capacity: u64,
    pub key_bytes: u64,
    pub flags: u64,
    pub sequence: u64,
}
#[repr(C)]
pub struct InputState {
    pub size: u64,
    pub version: u64,
    pub source: u64,
    pub sequence: u64,
    pub modifiers: u64,
    pub flags: u64,
    pub keys: [u8; INPUT_KEY_BYTES],
}
#[repr(C)]
pub struct InputCaps {
    pub size: u64,
    pub version: u64,
    pub source: u64,
    pub types: u64,
    pub flags: u64,
    pub reserved: u64,
    pub keys: [u8; INPUT_KEY_BYTES],
}
/// # Safety
/// Caller supplies initialized size/version and exclusively borrowed resident
/// writable output. Ignore output on any negative return.
pub unsafe fn input_get_info(handle: u64, d: &mut InputInfo) -> i64 {
    // SAFETY: caller guarantees output residency and initialization.
    unsafe { ioctl(handle, INPUT_INFO, d as *mut _ as u64) }
}
/// # Safety
/// Same resident-output and initialization requirements as input_get_info.
pub unsafe fn input_get_caps(handle: u64, d: &mut InputCaps) -> i64 {
    // SAFETY: caller guarantees output residency and initialization.
    unsafe { ioctl(handle, INPUT_CAPS, d as *mut _ as u64) }
}
#[repr(C)]
pub struct PointerCaps {
    pub size: u64,
    pub version: u64,
    pub source: u64,
    pub axes: u64,
}
const _: () = assert!(core::mem::size_of::<PointerCaps>() == 32);

/// # Safety
/// Initialize size=32 and version=1 and supply exclusively borrowed resident
/// writable output. Ignore output on failure.
pub unsafe fn pointer_get_caps(handle: u64, d: &mut PointerCaps) -> i64 {
    // SAFETY: caller guarantees output residency and initialization.
    unsafe { ioctl(handle, POINTER_CAPS, d as *mut _ as u64) }
}
/// # Safety
/// Same output requirements as input_get_info. Serializes consumption on this
/// subscription and discards its old queue only on success. Observed state only.
pub unsafe fn input_sync(handle: u64, d: &mut InputState) -> i64 {
    // SAFETY: caller guarantees output residency and initialization.
    unsafe { ioctl(handle, INPUT_SYNC, d as *mut _ as u64) }
}

/// Request Num (bit 0) / Caps (bit 1) indicators; mask is immediate, no memory
/// argument. Requires raw CONTROL or seat OUTPUT. Returns accepted-source count,
/// not hardware completion or authoritative lock state. Unsupported sources are
/// skipped; multi-source submission can return a partial count. See SYSCALLS.md.
pub fn input_set_leds(h: u64, mask: u64) -> i64 {
    // SAFETY: this operation has immediate arguments only and retains no memory.
    unsafe { ioctl(h, INPUT_SET_LEDS, mask) }
}

pub const STARTUP_STAGE: u64 = 0;
pub const STARTUP_COMPLETE: u64 = 1;
pub const STARTUP_FAILURE: u64 = 2;
pub const STARTUP_SERVICES_READY: u64 = 3;
/// Init alone can stop startup and wait for a local recovery or reboot choice.
pub const STARTUP_STOP: u64 = 4;

/// Call 41 reports a 1–40 byte printable ASCII status from bootstrap init or
/// a direct startup service. Init alone can close service reporting and enter
/// the session phase, or complete startup. A closed phase returns -EALREADY.
/// # Safety
/// `address` must remain readable and unmodified for `length` bytes. See SYSCALLS.md
/// for bootstrap authority, ASCII validation and terminal-phase errors.
pub unsafe fn startup_report(op: u64, address: u64, length: u64) -> i64 {
    // SAFETY: forwarded caller obligations.
    unsafe { raw(41, op, address, length) }
}

pub const GRAPHICS_INFO: u64 = 0x300;
pub const GRAPHICS_ACQUIRE: u64 = 0x301;
pub const GRAPHICS_PRESENT: u64 = 0x302;
pub const GRAPHICS_PRESENT_REGION: u64 = 0x304;
pub const GRAPHICS_PANEL_BRIGHTNESS: u64 = 0x305;
pub const GRAPHICS_PANEL_LID_LOCK: u64 = 0x306;
pub const GRAPHICS_RELEASE: u64 = 0x303;
pub const GRAPHICS_BGRX: u64 = 1;

#[repr(C)]
pub struct GraphicsInfo {
    pub size: u64,
    pub version: u64,
    pub generation: u64,
    pub connected: u64,
    pub width: u64,
    pub height: u64,
    pub stride: u64,
    pub frame_bytes: u64,
    pub format: u64,
}

#[repr(C)]
pub struct GraphicsPresent {
    pub size: u64,
    pub version: u64,
    pub generation: u64,
    pub pixels: u64,
    pub frame_bytes: u64,
    pub flags: u64,
}
#[repr(C)]
pub struct GraphicsPresentRegion {
    /// Use size=64, version=1 and flags=0. The source has full-frame stride.
    pub frame: GraphicsPresent,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
const _: () = assert!(core::mem::size_of::<GraphicsPresentRegion>() == 64);

const _: () = assert!(core::mem::size_of::<GraphicsInfo>() == 72);
const _: () = assert!(core::mem::size_of::<GraphicsPresent>() == 48);

/// # Safety
/// Initialize size=72 and version=1. The output must remain writable and
/// resident; ignore it on failure. Requires METADATA on a graphics stream.
pub unsafe fn graphics_get_info(h: u64, info: &mut GraphicsInfo) -> i64 {
    // SAFETY: the caller guarantees descriptor initialization and residency.
    unsafe { ioctl(h, GRAPHICS_INFO, info as *mut _ as u64) }
}

/// Acquire an exclusive lease on the shared graphics open. Requires WRITE and
/// CONTROL. Bootstrap init can pass the open at spawn, without redelegation.
pub fn graphics_acquire(h: u64) -> i64 {
    // SAFETY: this operation has no pointer arguments.
    unsafe { ioctl(h, GRAPHICS_ACQUIRE, 0) }
}

/// Select 1–10000 hundredths of a percent on the leased internal panel.
pub fn graphics_panel_brightness(h: u64, level: u64) -> i64 {
    // SAFETY: this operation has no pointer arguments.
    unsafe { ioctl(h, GRAPHICS_PANEL_BRIGHTNESS, level) }
}

/// Set the leased panel's lid lock policy and return its pending-latch bit.
pub fn graphics_panel_lid_lock(h: u64, enabled: bool) -> i64 {
    // SAFETY: this operation has no pointer arguments.
    unsafe { ioctl(h, GRAPHICS_PANEL_LID_LOCK, u64::from(enabled)) }
}

/// # Safety
/// Initialize size=48, version=1, and flags=0. Keep frame_bytes resident and
/// readable at pixels for the entire call. Coordinate writes to those bytes.
/// Requires both WRITE and CONTROL. See SYSCALLS.md for display failure semantics.
pub unsafe fn graphics_present(h: u64, frame: &GraphicsPresent) -> i64 {
    // SAFETY: the caller guarantees valid descriptor and pixel ranges.
    unsafe { ioctl(h, GRAPHICS_PRESENT, frame as *const _ as u64) }
}

/// # Safety
/// Initialize the descriptor and keep the selected pixel rows resident, readable
/// and stable until return. See SYSCALLS.md for stride, bounds and lease semantics.
pub unsafe fn graphics_present_region(h: u64, region: &GraphicsPresentRegion) -> i64 {
    // SAFETY: the caller guarantees valid descriptor and selected source rows.
    unsafe { ioctl(h, GRAPHICS_PRESENT_REGION, region as *const _ as u64) }
}

/// Release the lease on this open. Requires WRITE and CONTROL.
pub fn graphics_release(h: u64) -> i64 {
    // SAFETY: this operation has no pointer arguments.
    unsafe { ioctl(h, GRAPHICS_RELEASE, 0) }
}

// Managed seat rights and layouts match call 42 and ioctls 0x200/0x201.
pub const INPUT_MANAGER: u64 = 8;
pub const SEAT_CONTROL: u64 = 9;
pub const SEAT_SUBSCRIPTION: u64 = 10;
pub const SEAT_MANAGE: u64 = 1;
pub const SEAT_SUBSCRIBE: u64 = 2;
pub const SEAT_CONSUME: u64 = 4;
pub const SEAT_DELEGATE: u64 = 8;
pub const SEAT_OUTPUT: u64 = 16;
/// Call 42 operation for init to suspend (rights=1) or resume (rights=0)
/// a child input domain on the specified seat.
pub const SEAT_ROUTE_DOMAIN: u64 = 8;
pub const SEAT_SOURCE_KEYBOARD: u64 = 1;
pub const SEAT_SOURCE_OBSERVED: u64 = 2;
pub const SEAT_SOURCE_POINTER: u64 = 4;
pub const SEAT_SOURCE_TOUCHPAD: u64 = 8;
#[repr(C)]
pub struct SeatDesc {
    pub size: u64,
    pub version: u64,
    pub operation: u64,
    pub handle: u64,
    pub argument: u64,
    pub rights: u64,
    pub output: u64,
    pub output_bytes: u64,
}
#[repr(C)]
pub struct SeatInfo {
    pub size: u64,
    pub version: u64,
    pub seat: u64,
    pub record_bytes: u64,
    pub capacity: u64,
    pub inventory_generation: u64,
    pub stream_sequence: u64,
    pub flags: u64,
}
#[repr(C)]
pub struct SeatEntry {
    pub source: u64,
    pub sequence: u64,
    pub flags: u64,
    pub modifiers: u32,
    pub reserved: u32,
    pub keys: [u8; 96],
}
#[repr(C)]
pub struct SeatState {
    pub size: u64,
    pub version: u64,
    pub entries: u64,
    pub entry_capacity: u64,
    pub entry_count: u64,
    pub inventory_generation: u64,
    pub stream_sequence: u64,
    pub aggregate_modifiers: u64,
    pub flags: u64,
    pub reserved: u64,
}
/// # Safety
/// Descriptor must remain readable. No pointed-to output is used by call 42.
pub unsafe fn seat_control(d: &SeatDesc) -> i64 {
    // SAFETY: caller guarantees descriptor readability through return.
    unsafe { raw(42, d as *const _ as u64, 0, 0) }
}
/// # Safety
/// Output must be resident, exclusively writable and have initialized size/version.
pub unsafe fn seat_get_info(h: u64, d: &mut SeatInfo) -> i64 {
    // SAFETY: caller guarantees initialized, exclusive resident output.
    unsafe { ioctl(h, 0x200, d as *mut _ as u64) }
}
/// A coherent active console FIFO snapshots before the first complete unread
/// report. Success skips a partial report's suffix and preserves complete
/// reports. With no complete report, after loss or isolation, and for ordinary
/// seat subscriptions, SYNC uses the live boundary. Failure consumes no input.
/// # Safety
/// Descriptor and entries must remain resident and exclusively writable. Ignore
/// tentative output on failure except entry_count on ERANGE; retry EAGAIN.
pub unsafe fn seat_sync(h: u64, d: &mut SeatState) -> i64 {
    // SAFETY: caller pins exclusive resident descriptor/entry storage.
    unsafe { ioctl(h, 0x201, d as *mut _ as u64) }
}

/// Request SYNC version 2 and return the FIFO's last loss generation on success.
/// Zero means no loss. Compare generations only within the same FIFO.
/// # Safety
/// Same descriptor and entry storage requirements as [`seat_sync`].
pub unsafe fn seat_sync_with_loss(h: u64, d: &mut SeatState) -> Result<u64, i64> {
    d.version = 2;
    // SAFETY: caller pins exclusive resident descriptor/entry storage.
    match unsafe { seat_sync(h, d) } {
        0 => Ok(d.reserved),
        error => Err(error),
    }
}

/// UTC Unix seconds, or -ENODATA for unavailable/invalid RTC, -EOVERFLOW.
/// # Safety
/// Must execute in a native Gultall userspace process.
pub unsafe fn wall_time() -> i64 {
    // SAFETY: pointer-free call in the native userspace context.
    unsafe { raw(43, 0, 0, 0) }
}
/// Native console control: 0 clears/homes (returns 0), 1 returns positive columns,
/// 2 returns positive usable rows, and 3 returns terminal feature bits (0 for a
/// plain hosted console, CONSOLE_FEATURE_ANSI for a framebuffer or ANSI host).
/// On ANSI consoles, clear/home preserves parser state, style and visibility.
/// RSI/RDX ignored; unsupported/no grid returns -EOPNOTSUPP (-95).
/// # Safety
/// Caller must coordinate output with other console writers if it needs ordering.
pub unsafe fn console_control(op: u64) -> i64 {
    // SAFETY: pointer-free call; caller handles console ordering.
    unsafe { raw(44, op, 0, 0) }
}

#[path = "environment.rs"]
pub mod environment;
pub use environment::Environment;

/// M15e console startup roles. Borrowed kernel startup storage, never retargeted.
#[repr(C)]
pub struct StartupConsole {
    pub base: StartupEnvironment,
    pub console_output: u64,
    pub console_input: u64,
}
/// Flags at byte 16 of the 128-byte console spawn descriptor. Creating a job
/// requires a lending endpoint and u64::MAX in output_grant.
pub const SPAWN_JOB: u64 = 1;
pub const SPAWN_BACKGROUND: u64 = 2;
/// Console launch plan. output_grant is a one-based descriptor grant slot, or
/// u64::MAX for a new loan endpoint. Zero means no output. A background job
/// receives the same endpoint but cannot read until its lender activates it.
#[repr(C)]
pub struct SpawnConsoleDesc {
    pub base: SpawnEnvironmentDesc,
    pub foreground: u64,
    pub console_rights: u64,
    pub output_grant: u64,
    pub input_authority: u64,
    pub input_profile: u64,
}
/// Version 4, 152 bytes. Zero selects the child's default console,
/// STREAM_INHERIT requires the parent's corresponding stream. STREAM_INHERIT_IF_AVAILABLE
/// inherits it when the parent has a binding or directional console default, otherwise
/// it selects the child default. Neither selector grants console rights. Other
/// values name directional pipe or regular-file handles in the parent table.
/// When spawn delegates a console lease, inherited console stdin uses the
/// child's new default endpoint and its READ right.
#[repr(C)]
pub struct SpawnStreamsDesc {
    pub base: SpawnConsoleDesc,
    pub stdin_handle: u64,
    pub stdout_handle: u64,
    pub stderr_handle: u64,
}
/// Call 38 version 8. Append sorted explicit hosted descriptor sources to
/// the stream layout. The base foreground word optionally retains a cwd.
#[repr(C)]
pub struct SpawnHostedDesc {
    pub base: SpawnStreamsDesc,
    pub fds: u64,
    pub fd_count: u64,
}
const _: () = assert!(size_of::<SpawnHostedDesc>() == 168 && size_of::<SpawnFd>() == 16);
const _: () = assert!(size_of::<SpawnStreamsDesc>() == 152 && size_of::<PipeEnds>() == 16);

/// Version 5, 160 bytes. Bootstrap init joins a child to the given active
/// local login and sets its cwd to that login's verified home. Older versions
/// inherit login membership from the parent. Startup stays at version 4.
#[repr(C)]
pub struct SpawnLoginDesc {
    pub base: SpawnStreamsDesc,
    pub session: u64,
}

/// Version 6, 168 bytes. Bootstrap init assigns a role to a native service
/// image loaded through protected bindings. Zero session keeps the service
/// outside a login. Startup stays at version 4.
#[repr(C)]
pub struct SpawnServiceDesc {
    pub base: SpawnLoginDesc,
    pub role: u64,
}
pub const SERVICE_PROTECTED: u64 = 0;
pub const SERVICE_CRASH_CONSUMER: u64 = 1;
pub const SERVICE_RUNAS_BROKER: u64 = 2;
pub const SERVICE_GREETER: u64 = 3;
pub const SERVICE_COMPOSITOR: u64 = 4;
pub const SERVICE_STORAGE_FIXTURE: u64 = 5;
const _: () = assert!(size_of::<SpawnServiceDesc>() == 168);

pub const LOGIN_CREATE: u64 = 1;
pub const LOGIN_CLOSE: u64 = 2;
pub const LOGIN_STATUS: u64 = 3;
pub const LOGIN_SELF_ACCOUNT: u64 = 4;
pub const LOGIN_ADMINISTRATOR_ACCOUNT: i64 = 1;
pub const LOGIN_SELF_SESSION: u64 = 5;
pub const LOGIN_DIRECTORY: u64 = 6;
pub const LOGIN_LOOKUP_DIRECTORY: u64 = 7;
pub const LOGIN_CREATE_GREETER: u64 = 8;
pub const LOGIN_SETTINGS_ENDPOINT: u64 = 9;
pub const LOGIN_CREATE_MAINTENANCE: u64 = 10;
pub const LOGIN_PROVISION_HOME: u64 = 11;
pub const LOGIN_ACCOUNT_ENDPOINT: u64 = 12;
/// Use a v1 LoginDesc with the control handle and counted, sorted UUID bytes
/// in name and name_bytes. Partition selects a registered UUID, or zero for
/// the origin account. Retain the tag bytes through return.
pub const LOGIN_PREPARE_TAGS: u64 = 13;
/// Consume the prepared snapshot for the selected UUID with no buffers.
pub const LOGIN_PUBLISH_TAGS: u64 = 14;
/// Discard the prepared snapshot with the control handle and no buffers.
pub const LOGIN_DISCARD_TAGS: u64 = 15;
/// Init passes the current signed-in control handle and receives a separate
/// greeter control handle. This greeter has no local power authority.
pub const LOGIN_CREATE_UNLOCK_GREETER: u64 = 16;

/// Bootstrap-only recovery of the pending reserved Administrator home.
pub const LOGIN_PROVISION_ADMIN_HOME: u64 = 17;
/// Bootstrap-only verification of a bound home without opening a login.
pub const LOGIN_VALIDATE_HOME: u64 = 18;
/// Bootstrap-only validation of the primary volume's policy file protection.
pub const LOGIN_CHECK_RUNAS_POLICY: u64 = 19;
/// Bootstrap-only retirement of an active direct Administrator login.
pub const LOGIN_CLOSE_DIRECT_ADMIN: u64 = 20;
/// Version 1. Supply the session control handle, authenticated sender
/// process in account, and origin generation in home_generation. Runasd
/// can use its broker RECEIVE grant in place of a login control handle.
pub const LOGIN_CHECK_SENDER: u64 = 21;
/// Version 1. Supply the session control handle and account UUID in partition.
/// Begin fences new admission for the UUID until the session ends or abort.
pub const LOGIN_BEGIN_ACCOUNT_RETIREMENT: u64 = 22;
/// Release the fence after a definitively failed durable account edit.
pub const LOGIN_ABORT_ACCOUNT_RETIREMENT: u64 = 23;
/// Version 2. Supply the origin control handle and the target account's
/// partition and bound home. Returns a bootstrap-private reservation handle.
pub const LOGIN_RESERVE_PRINCIPAL: u64 = 24;
/// Validate the sender and return three u64 words in name (24 resident bytes).
/// Account is the sender process, home_generation its origin generation, and
/// the first eight bytes of partition hold its authenticated hosted terminal.
/// Runasd can use its broker RECEIVE grant in place of a login control handle.
pub const LOGIN_LAUNCH_CONTEXT: u64 = 25;
/// Same sender selector as LOGIN_LAUNCH_CONTEXT with no output. Invalidate
/// reusable verification for the sender's hosted terminal.
pub const LOGIN_FORGET_VERIFICATION: u64 = 26;
/// Advance the session verification generation and deny new admission checks.
pub const LOGIN_SUSPEND_VERIFICATION: u64 = 27;
/// Allow new admission checks while preserving the advanced generation.
pub const LOGIN_RESUME_VERIFICATION: u64 = 28;
/// Capture an exact private snapshot for the authenticated sender and reserved
/// target. Name/name_bytes are the resident pathname, account the sender PID,
/// and home_generation the origin generation. Partition contains the target
/// reservation and the protection selector (1 for an absolute protected path).
/// The handle is the origin control. Returns a private executable witness.
pub const LOGIN_CAPTURE_EXECUTABLE: u64 = 29;
/// Check the current bindings and bytes against the witness in handle.
/// Other payload fields are zero. The witness confers no spawn authority.
pub const LOGIN_REVALIDATE_EXECUTABLE: u64 = 30;
/// Qualification-only broker publication. Production kernels reject version 3.
pub const LOGIN_BROKER_TEST_SPAWN: u64 = 31;
/// Qualification-only query for the committed child identity on a witness.
pub const LOGIN_BROKER_TEST_PUBLISHED: u64 = 32;
/// Bootstrap init creates the authenticated runasd endpoint for an installed
/// login or a live login on the image's paired data volume.
/// A request attaches SEND|SHUTDOWN for its reply first and optional RECEIVE
/// for its counted request carrier second.
pub const LOGIN_RUNAS_ENDPOINT: u64 = 33;
/// Runasd uses its RECEIVE grant and authenticated sender to revoke verification.
pub const LOGIN_RUNAS_FORGET: u64 = 34;
/// Bootstrap init derives SEND and SHUTDOWN without retaining RECEIVE.
pub const LOGIN_RUNAS_CONTROL: u64 = 35;
/// Read or commit a protected launch or denial slot using the broker grant.
pub const LOGIN_RUNAS_AUDIT_SLOT: u64 = 36;
/// Read the protected policy bytes and native binding through the broker grant.
pub const LOGIN_RUNAS_POLICY_SNAPSHOT: u64 = 37;
/// Bootstrap init brackets replacement of the installed runas policy.
pub const LOGIN_RUNAS_POLICY_UPDATE: u64 = 38;
/// Resolve and pin a canonical target through the broker RECEIVE grant.
pub const LOGIN_RUNAS_RESERVE_TARGET: u64 = 39;
/// Bootstrap init brackets tag updates for one login.
pub const LOGIN_RUNAS_TAG_UPDATE: u64 = 40;
pub const LOGIN_RUNAS_AUDIT_IDENTITY: u64 = 41;
pub const LOGIN_RUNAS_REQUEST_SIZE: u64 = 42;
pub const LOGIN_RUNAS_SPAWN: u64 = 43;
pub const LOGIN_RUNAS_PUBLISHED: u64 = 44;
pub const LOGIN_RUNAS_CREDENTIALS_BEGIN: u64 = 45;
pub const LOGIN_RUNAS_CREDENTIALS_END: u64 = 46;
pub const LOGIN_RUNAS_POLICY_GENERATION: u64 = 47;
pub const LOGIN_RUNAS_PARENT: u64 = 48;
pub const LOGIN_RUNAS_RECOVER_COMPLETION: u64 = 49;
pub const LOGIN_RUNAS_CHECK_REMOUNT: u64 = 51;
pub const LOGIN_EXECUTABLE_LOCATION: u64 = 52;
/// Bootstrap-only installed clock edit. Supply the session handle, sender
/// process ID in account, origin session in home_generation, and UTC Unix
/// seconds in the low eight little-endian partition bytes. The live sender
/// must be the directly signed-in machine owner or effective Administrator.
pub const LOGIN_SET_CLOCK: u64 = 53;
pub const RUNAS_VERIFIED_REMOUNT: u64 = 2;

/// Validate the protected native remount witness and its administrative caller.
/// The optional output receives the designated machine owner's policy UUID.
pub fn runas_check_remount(witness: u64, owner: Option<&mut [u8; 16]>) -> i64 {
    let (name, name_bytes) = owner.map_or((0, 0), |uuid| (uuid.as_mut_ptr() as u64, 16));
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_RUNAS_CHECK_REMOUNT,
        handle: witness,
        name,
        name_bytes,
        ..LoginDesc::default()
    };
    // SAFETY: the descriptor and optional exclusive output stay resident.
    unsafe { login_control(&descriptor) }
}
pub const RUNAS_TAG_BEGIN: u64 = 1;
pub const RUNAS_TAG_FINISH: u64 = 2;
pub const RUNAS_POLICY_GENERATION: u64 = 0;
pub const RUNAS_POLICY_BEGIN: u64 = 1;
pub const RUNAS_POLICY_COMMITTED: u64 = 2;
pub const RUNAS_POLICY_UNCERTAIN: u64 = 3;
pub const RUNAS_AUDIT_SLOT_BYTES: usize = 512;
pub const RUNAS_AUDIT_SLOT_COUNT: u64 = 16384;
pub const RUNAS_DENIAL_SLOT_COUNT: u64 = 8192;

/// Return the boot ID and this broker incarnation's process ID, in that order.
pub fn runas_audit_identity(handle: u64, bytes: &mut [u8; 24]) -> i64 {
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_RUNAS_AUDIT_IDENTITY,
        handle,
        name: bytes.as_mut_ptr() as u64,
        name_bytes: bytes.len() as u64,
        ..LoginDesc::default()
    };
    // SAFETY: the descriptor and exclusive 24-byte output remain resident.
    unsafe { login_control(&descriptor) }
}

/// Durably fund the entire native launch allocation. Supply the runasd RECEIVE
/// grant, or the active installed login control when called by bootstrap init.
/// A failure may leave a partial reservation. Retrying preserves records.
pub fn runas_audit_reserve(handle: u64) -> i64 {
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_RUNAS_AUDIT_SLOT,
        handle,
        account: 4,
        ..LoginDesc::default()
    };
    // SAFETY: the resident descriptor only uses immediate fields.
    unsafe { login_control(&descriptor) }
}

#[repr(u64)]
enum AuditOperation {
    ReadLaunch = 0,
    WriteLaunch = 1,
    ReadDenial = 2,
    WriteDenial = 3,
    BufferLaunch = 5,
    BufferDenial = 6,
}

fn runas_audit_slot(handle: u64, slot: u64, bytes: u64, operation: AuditOperation) -> i64 {
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_RUNAS_AUDIT_SLOT,
        handle,
        account: operation as u64,
        name: bytes,
        name_bytes: RUNAS_AUDIT_SLOT_BYTES as u64,
        home_inode: slot,
        ..LoginDesc::default()
    };
    // SAFETY: the wrapper callers pin their buffers through the synchronous call.
    unsafe { login_control(&descriptor) }
}

/// Return the full slot count, zero beyond EOF, or a negative errno.
/// Bootstrap init can read with the active installed login control.
pub fn runas_audit_read(handle: u64, slot: u64, bytes: &mut [u8; RUNAS_AUDIT_SLOT_BYTES]) -> i64 {
    runas_audit_slot(
        handle,
        slot,
        bytes.as_mut_ptr() as u64,
        AuditOperation::ReadLaunch,
    )
}

/// Return the full slot count only once the native ext4 commit succeeds.
pub fn runas_audit_write(handle: u64, slot: u64, bytes: &[u8; RUNAS_AUDIT_SLOT_BYTES]) -> i64 {
    runas_audit_slot(
        handle,
        slot,
        bytes.as_ptr() as u64,
        AuditOperation::WriteLaunch,
    )
}

/// Stage one launch slot in the native ext4 write cache.
pub fn runas_audit_buffer(handle: u64, slot: u64, bytes: &[u8; RUNAS_AUDIT_SLOT_BYTES]) -> i64 {
    runas_audit_slot(
        handle,
        slot,
        bytes.as_ptr() as u64,
        AuditOperation::BufferLaunch,
    )
}

/// Read the independent denial allocation, with the same transfer contract.
pub fn runas_denial_read(handle: u64, slot: u64, bytes: &mut [u8; RUNAS_AUDIT_SLOT_BYTES]) -> i64 {
    runas_audit_slot(
        handle,
        slot,
        bytes.as_mut_ptr() as u64,
        AuditOperation::ReadDenial,
    )
}

/// Commit a denial slot. EAGAIN means the launch allocation is unfunded.
pub fn runas_denial_write(handle: u64, slot: u64, bytes: &[u8; RUNAS_AUDIT_SLOT_BYTES]) -> i64 {
    runas_audit_slot(
        handle,
        slot,
        bytes.as_ptr() as u64,
        AuditOperation::WriteDenial,
    )
}

/// Stage one denial slot. EAGAIN means the launch allocation is unfunded.
pub fn runas_denial_buffer(handle: u64, slot: u64, bytes: &[u8; RUNAS_AUDIT_SLOT_BYTES]) -> i64 {
    runas_audit_slot(
        handle,
        slot,
        bytes.as_ptr() as u64,
        AuditOperation::BufferDenial,
    )
}

/// Return the current protected policy size. A subsequent replacement can
/// change the size before the broker reads it.
pub fn runas_policy_size(handle: u64) -> i64 {
    runas_policy_snapshot(handle, 0, 0, 0)
}

/// Return the size of the queued packet on an attached runas request carrier.
/// An empty queue returns EAGAIN. A later nonblocking receive can race the sender.
pub fn runas_request_size(handle: u64) -> i64 {
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_RUNAS_REQUEST_SIZE,
        handle,
        ..LoginDesc::default()
    };
    // SAFETY: the descriptor contains only immediate values.
    unsafe { login_control(&descriptor) }
}

/// Copy the current policy, its boot-local identities, and policy generation.
/// ERANGE means the nonempty output buffer is too small for the policy now.
pub fn runas_policy_read(handle: u64, bytes: &mut [u8], binding: &mut [u64; 3]) -> i64 {
    if bytes.is_empty() {
        return -22;
    }
    runas_policy_snapshot(
        handle,
        bytes.as_mut_ptr() as u64,
        bytes.len() as u64,
        binding.as_mut_ptr() as u64,
    )
}

/// Bootstrap init brackets the durable replacement and supplies its generation
/// when reporting the result. The account worker is the sole runtime writer.
pub fn runas_policy_update(operation: u64, generation: u64) -> i64 {
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_RUNAS_POLICY_UPDATE,
        account: operation,
        home_generation: generation,
        ..LoginDesc::default()
    };
    // SAFETY: resident descriptor with immediate values only.
    unsafe { login_control(&descriptor) }
}

/// Pin the named target, returning its private handle and nonsecret UUID.
pub fn runas_reserve_target(endpoint: u64, name: &[u8], uuid: &mut [u8; 16]) -> i64 {
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_RUNAS_RESERVE_TARGET,
        handle: endpoint,
        name: name.as_ptr() as u64,
        name_bytes: name.len() as u64,
        home_inode: uuid.as_mut_ptr() as u64,
        ..LoginDesc::default()
    };
    // SAFETY: counted name and exclusive UUID result remain resident.
    unsafe { login_control(&descriptor) }
}

/// Capture an immutable, private executable witness for this sender and target.
pub fn runas_capture_executable(
    endpoint: u64,
    reservation: u64,
    sender: &MessageSender,
    path: &[u8],
    protected: bool,
) -> i64 {
    let mut partition = [0; 16];
    partition[..8].copy_from_slice(&reservation.to_le_bytes());
    partition[8..].copy_from_slice(&u64::from(protected).to_le_bytes());
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_CAPTURE_EXECUTABLE,
        handle: endpoint,
        account: sender.process,
        name: path.as_ptr() as u64,
        name_bytes: path.len() as u64,
        partition,
        home_generation: sender.session,
        ..LoginDesc::default()
    };
    // SAFETY: the descriptor and counted path remain resident.
    unsafe { login_control(&descriptor) }
}

/// Recheck the captured path, bytes and both identities against the live login.
pub fn runas_revalidate_executable(witness: u64) -> i64 {
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_REVALIDATE_EXECUTABLE,
        handle: witness,
        ..LoginDesc::default()
    };
    // SAFETY: resident descriptor with immediate values only.
    unsafe { login_control(&descriptor) }
}

/// Read the witness's immutable absolute source pathname without a terminator.
/// An empty output queries the byte count. A short output returns -ERANGE.
pub fn runas_executable_location(witness: u64, output: &mut [u8]) -> i64 {
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_EXECUTABLE_LOCATION,
        handle: witness,
        name: if output.is_empty() {
            0
        } else {
            output.as_mut_ptr() as u64
        },
        name_bytes: output.len() as u64,
        ..LoginDesc::default()
    };
    // SAFETY: the descriptor and exclusive counted output remain resident.
    unsafe { login_control(&descriptor) }
}

/// Bootstrap init brackets the tag writer's affected set and durable update.
pub fn runas_tag_update(session: u64, action: u64, generation: u64) -> i64 {
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_RUNAS_TAG_UPDATE,
        handle: session,
        account: action,
        home_generation: generation,
        ..LoginDesc::default()
    };
    // SAFETY: resident descriptor with immediate values only.
    unsafe { login_control(&descriptor) }
}

fn runas_policy_snapshot(handle: u64, bytes: u64, capacity: u64, binding: u64) -> i64 {
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_RUNAS_POLICY_SNAPSHOT,
        handle,
        name: bytes,
        name_bytes: capacity,
        home_inode: binding,
        ..LoginDesc::default()
    };
    // SAFETY: the wrappers supply disjoint resident outputs, or a size query.
    unsafe { login_control(&descriptor) }
}

#[repr(C)]
#[derive(Default)]
pub struct LoginBrokerTestDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub operation: u64,
    pub witness: u64,
    pub terminal: u64,
    pub session_epoch: u64,
    pub terminal_epoch: u64,
    pub job_epoch: u64,
    pub deadline: u64,
    pub arguments: u64,
    pub argument_count: u64,
    pub environment: u64,
    pub environment_count: u64,
    pub policy_generation: u64,
}
const _: () = assert!(size_of::<LoginBrokerTestDesc>() == 120);
pub const LOGIN_BROKER_TEST_REWRITE: u64 = 1;
/// Read-only source pathname in a broker-launched interpreter.
pub const RUNAS_SCRIPT_SOURCE: &[u8] = b"/dev/fd/runas-script";

/// # Safety
/// Bootstrap init or the packaged daemon supplies its private witness and
/// keeps the descriptor and borrowed argument and environment ranges resident
/// through return. Success returns the wait handle in the client's table.
/// Concurrent tag or native filesystem changes can return ESTALE. Bootstrap
/// init may set LOGIN_BROKER_TEST_REWRITE to exercise the filesystem fence.
pub unsafe fn login_broker_test_spawn(desc: &LoginBrokerTestDesc) -> i64 {
    // SAFETY: the caller pins all input buffers through the synchronous call.
    unsafe { raw(53, desc as *const _ as u64, 0, 0) }
}

/// Publish the packaged daemon's one-shot executable witness.
/// Version 4 uses the allocated nonzero request sequence. The flags are
/// zero for ordinary delegation or RUNAS_VERIFIED_REMOUNT for the protected
/// remount executable after a fresh owner comparison.
///
/// # Safety
/// Keep the descriptor and its counted argument and environment ranges
/// resident through return. The returned WAIT handle belongs to the client.
pub unsafe fn runas_spawn(desc: &LoginRunasSpawnDesc) -> i64 {
    // SAFETY: the caller pins the descriptor and all its input ranges.
    unsafe { raw(53, desc as *const _ as u64, 0, 0) }
}

#[repr(C)]
pub struct LoginRunasSpawnDesc {
    pub base: LoginBrokerTestDesc,
    pub sequence: u64,
}
const _: () = assert!(size_of::<LoginRunasSpawnDesc>() == 128);

pub fn runas_policy_generation(endpoint: u64) -> i64 {
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_RUNAS_POLICY_GENERATION,
        handle: endpoint,
        ..LoginDesc::default()
    };
    // SAFETY: the descriptor contains only immediate values.
    unsafe { login_control(&descriptor) }
}

pub fn runas_parent(endpoint: u64, sender: &MessageSender, output: &mut [u8; 32]) -> i64 {
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_RUNAS_PARENT,
        handle: endpoint,
        account: sender.process,
        home_generation: sender.session,
        name: output.as_mut_ptr() as u64,
        name_bytes: output.len() as u64,
        ..LoginDesc::default()
    };
    // SAFETY: descriptor and exclusive result remain resident.
    unsafe { login_control(&descriptor) }
}

/// Return the existing WAIT handle in the authenticated recipient's table.
pub fn runas_recover_completion(endpoint: u64, sender: &MessageSender, child: u64) -> i64 {
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_RUNAS_RECOVER_COMPLETION,
        handle: endpoint,
        account: sender.process,
        home_generation: sender.session,
        home_inode: child,
        ..LoginDesc::default()
    };
    // SAFETY: resident descriptor carrying immediate selectors.
    unsafe { login_control(&descriptor) }
}

/// Report the process already published through the daemon's private witness.
/// ENOENT means this witness has not published a process.
pub fn runas_published(witness: u64) -> i64 {
    let desc = LoginBrokerTestDesc {
        size: size_of::<LoginBrokerTestDesc>() as u64,
        version: 3,
        operation: LOGIN_RUNAS_PUBLISHED,
        witness,
        ..LoginBrokerTestDesc::default()
    };
    // SAFETY: the resident descriptor carries only the immediate witness.
    unsafe { raw(53, &desc as *const _ as u64, 0, 0) }
}

/// Return the published child ID, or ENOENT if none was published through
/// this witness. Bootstrap init and the packaged daemon can query their own
/// witnesses on qualification kernels.
pub fn login_broker_test_published(witness: u64) -> i64 {
    let desc = LoginBrokerTestDesc {
        size: size_of::<LoginBrokerTestDesc>() as u64,
        version: 3,
        operation: LOGIN_BROKER_TEST_PUBLISHED,
        witness,
        ..LoginBrokerTestDesc::default()
    };
    // SAFETY: the descriptor stays resident and carries no counted ranges.
    unsafe { raw(53, (&desc as *const LoginBrokerTestDesc) as u64, 0, 0) }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct LoginLaunchContext {
    pub verification: u64,
    pub terminal_verification: u64,
    pub job_generation: u64,
}
const _: () = assert!(size_of::<LoginLaunchContext>() == 24);

/// Revalidate the process from an earlier authenticated broker receive.
pub fn runas_check_sender(endpoint: u64, sender: &MessageSender) -> i64 {
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_CHECK_SENDER,
        handle: endpoint,
        account: sender.process,
        home_generation: sender.session,
        ..LoginDesc::default()
    };
    // SAFETY: the descriptor is resident and carries only immediate values.
    unsafe { login_control(&descriptor) }
}

/// Get the live launch generations of an authenticated broker request.
pub fn runas_launch_context(
    endpoint: u64,
    sender: &MessageSender,
) -> Result<LoginLaunchContext, i64> {
    let mut output = LoginLaunchContext::default();
    let mut partition = [0; 16];
    partition[..8].copy_from_slice(&sender.terminal.to_le_bytes());
    let descriptor = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_LAUNCH_CONTEXT,
        handle: endpoint,
        account: sender.process,
        home_generation: sender.session,
        partition,
        name: (&mut output as *mut LoginLaunchContext) as u64,
        name_bytes: size_of::<LoginLaunchContext>() as u64,
        ..LoginDesc::default()
    };
    // SAFETY: the descriptor and exclusive output remain resident.
    match unsafe { login_control(&descriptor) } {
        0 => Ok(output),
        error => Err(error),
    }
}

/// Version 1 local login control for operations other than account creation. Init-only
/// status and close return 0 active, 1 draining, or 2 retired. Self queries
/// return 0 for callers without an active identity. SELF_ACCOUNT selects the
/// effective process account, while SELF_SESSION selects its origin login.
/// LOOKUP_DIRECTORY installs
/// a LOOKUP-only handle for the calling process's active login.
#[repr(C)]
#[derive(Default)]
pub struct LoginDesc {
    pub size: u64,
    pub version: u64,
    pub flags: u64,
    pub operation: u64,
    pub handle: u64,
    pub account: u64,
    pub name: u64,
    pub name_bytes: u64,
    pub partition: [u8; 16],
    pub home_inode: u64,
    pub home_generation: u64,
}

/// Version 2, 112-byte account control. For CREATE, init supplies the protected record's
/// local ID, counted name, partition GUID, home inode and generation, and UUID.
#[repr(C)]
pub struct LoginCreateDesc {
    pub base: LoginDesc,
    pub uuid: [u8; 16],
}

const _: () = assert!(
    size_of::<SpawnLoginDesc>() == 160
        && size_of::<LoginDesc>() == 96
        && size_of::<LoginCreateDesc>() == 112
);

/// # Safety
/// The descriptor and counted name must remain readable through return.
/// Supply LOGIN_CREATE to open a session or LOGIN_VALIDATE_HOME to check
/// the partition and direct home binding without admitting a session. Use
/// LOGIN_RESERVE_PRINCIPAL to reserve the target in an active origin login.
pub unsafe fn login_create(desc: &LoginCreateDesc) -> i64 {
    // SAFETY: the caller supplies stable, readable inputs.
    unsafe { raw(53, desc as *const _ as u64, 0, 0) }
}

/// # Safety
/// Use LOGIN_PROVISION_HOME for ordinary enrollment or
/// LOGIN_PROVISION_ADMIN_HOME with the pending record's exact partition,
/// ID, name and UUID. Keep the descriptor and name readable and base.handle
/// pointing to a writable pair of u64s for the inode and generation.
pub unsafe fn login_provision_home(desc: &LoginCreateDesc) -> i64 {
    // SAFETY: the caller supplies resident input and output storage.
    unsafe { raw(53, desc as *const _ as u64, 0, 0) }
}

/// # Safety
/// The descriptor must remain readable through return. LOGIN_LAUNCH_CONTEXT
/// also requires its resident writable output through return.
pub unsafe fn login_control(desc: &LoginDesc) -> i64 {
    // SAFETY: the caller supplies readable, stable inputs for the selected operation.
    unsafe { raw(53, desc as *const _ as u64, 0, 0) }
}

pub const LOGIN_SELF_IDENTITY: u64 = 54;
pub const SELF_IDENTITY_HEADER_BYTES: usize = 40;

/// Read the effective account and a snapshot of its tag memberships.
/// None queries the required size. The result starts with two little-endian
/// u32 values (local account ID and name length), followed by 32 name bytes
/// and sorted 16-byte tag UUIDs. ERANGE leaves a short buffer untouched.
pub fn self_identity(output: Option<&mut [u8]>) -> i64 {
    let (name, name_bytes) = output.map_or((0, 0), |bytes| {
        (bytes.as_mut_ptr() as u64, bytes.len() as u64)
    });
    let desc = LoginDesc {
        size: size_of::<LoginDesc>() as u64,
        version: 1,
        operation: LOGIN_SELF_IDENTITY,
        name,
        name_bytes,
        ..LoginDesc::default()
    };
    // SAFETY: the descriptor and exclusive output slice remain resident through return.
    unsafe { login_control(&desc) }
}

/// Version 2 filesystem open with a 56-byte descriptor. A nonzero authority
/// is validated before create publication. A failed create leaves no new
/// entry. Only raw input opens retain the input domain.
#[repr(C)]
pub struct FsOpenAuthorizedDesc {
    pub base: FsOpenDesc,
    pub authority: u64,
}
/// Console operation descriptor; see docs/SYSCALLS.md for rights and errors.
#[repr(C)]
pub struct ConsoleDesc {
    pub size: u64,
    pub version: u64,
    pub operation: u64,
    pub handle: u64,
    pub argument: u64,
    pub rights: u64,
    pub reserved: [u64; 2],
}
/// Execute an explicitly authorized console operation.
/// # Safety
/// The descriptor must remain readable for the entire call. For HOST_DRAIN,
/// its argument must name 256 resident bytes held exclusively writable for the
/// entire call. For HOST_PASTE_BEGIN and HOST_PASTE_APPEND, the secondary
/// descriptor and any counted source bytes must remain readable and stable
/// for the call. Discard tentative destination bytes on failure. See
/// docs/SYSCALLS.md for the operation-specific handle and ownership rules.
pub unsafe fn console_session(descriptor: &ConsoleDesc) -> i64 {
    // SAFETY: caller forwards operation-specific obligations; descriptor borrowed.
    unsafe { raw(45, descriptor as *const _ as u64, 0, 0) }
}
/// Isolate input on the active leaf lease using a READ_INPUT endpoint.
/// The caller must lead the lease or belong to its foreground job and share
/// the job leader's identity transition. Returns 0 or negative errno.
/// The first success clears pending input and marks the lease for discard
/// on return. Repeats preserve new records. Synchronize before subsequent reads.
pub fn console_isolate_input(handle: u64) -> i64 {
    console_input_policy(30, handle)
}

/// Open the terminal behind stdout with a nontransferable READ|WRITE|QUERY
/// handle on the caller's active foreground job lease. Returns negative errno
/// for redirected stdout, another active job, or a different identity transition.
pub fn console_open_job_terminal() -> i64 {
    console_input_policy(CONSOLE_OPEN_JOB_TERMINAL, 0)
}

/// Return 0 or 1 for the controller's child lease, or negative errno.
pub fn console_loan_isolated(handle: u64) -> i64 {
    console_input_policy(31, handle)
}

/// Activate the lender's live background or stopped job. Returns 0 on transfer, 1 when
/// the child already exited without a transfer, or negative errno.
pub fn console_job_foreground(handle: u64) -> i64 {
    console_input_policy(32, handle)
}

/// Wait for a quiescent stop and recover input (0), or observe terminal retirement (1).
pub fn console_job_wait_stop(handle: u64) -> i64 {
    console_input_policy(33, handle)
}

/// Resume a stopped job without transferring input. Returns 0 on resume or
/// 1 if the job is already terminating.
pub fn console_job_background(handle: u64) -> i64 {
    console_input_policy(34, handle)
}

fn console_input_policy(operation: u64, handle: u64) -> i64 {
    let descriptor = ConsoleDesc {
        size: 64,
        version: 1,
        operation,
        handle,
        argument: 0,
        rights: 0,
        reserved: [0; 2],
    };
    // SAFETY: these scalar operations borrow only the local descriptor.
    unsafe { console_session(&descriptor) }
}
const _: () = assert!(
    core::mem::size_of::<StartupConsole>() == 96
        && core::mem::size_of::<SpawnConsoleDesc>() == 128
        && core::mem::size_of::<FsOpenAuthorizedDesc>() == 56
        && core::mem::size_of::<ConsoleDesc>() == 64
);

pub const CONSOLE_CONTROL: u64 = 11;
pub const CONSOLE_ENDPOINT: u64 = 12;
pub const CONSOLE_CONTROLLER: u64 = 13;
pub const INPUT_SUPERVISOR: u64 = 14;
pub const CONSOLE_WRITE: u64 = 1;
pub const CONSOLE_READ: u64 = 2;
pub const CONSOLE_QUERY: u64 = 4;
pub const CONSOLE_PRESENT: u64 = 8;
pub const CONSOLE_INDICATORS: u64 = 16;
pub const CONSOLE_TRANSFER: u64 = 32;
pub const CONSOLE_DELEGATE: u64 = 64;
pub const CONSOLE_FEATURE_ANSI: u64 = 1;
/// Pass the host's presentation feature mask in ConsoleDesc::rights (0 for plain
/// or CONSOLE_FEATURE_ANSI); any other bit is EINVAL. The handle must be zero.
pub const CONSOLE_HOST_CREATE: u64 = 24;
pub const CONSOLE_HOST_RESIZE: u64 = 25;
pub const CONSOLE_HOST_KEY: u64 = 26;
pub const CONSOLE_HOST_RESET_KEYS: u64 = 27;
/// Argument points to a resident writable buffer. RAX is the number of bytes,
/// zero for clear/home, CONSOLE_HOST_DRAIN_RESET for an ANSI recovery boundary,
/// or -11 if no record is available. Neither control result writes the buffer.
pub const CONSOLE_HOST_DRAIN: u64 = 28;
/// Wait for a queued record. Returns 0 without consuming it.
pub const CONSOLE_HOST_WAIT_OUTPUT: u64 = 29;
/// Opt in to tagging subsequent virtual reports with an explicit lock mask.
/// Requires hosted session CONTROL. Pass only LED_NUM/LED_CAPS in argument
/// and zero in rights. This does not generate input or grant physical output.
pub const CONSOLE_HOST_SET_LOCKS: u64 = 35;
pub const CONSOLE_CAN_LEND: u64 = 37;
pub const CONSOLE_OPEN_JOB_TERMINAL: u64 = 38;
pub const CONSOLE_HOST_PASTE_ROUTE: u64 = 39;
pub const CONSOLE_HOST_PASTE_BEGIN: u64 = 40;
pub const CONSOLE_HOST_PASTE_APPEND: u64 = 41;
pub const CONSOLE_HOST_PASTE_FINISH: u64 = 42;
pub const CONSOLE_HOST_PASTE_ABORT: u64 = 43;
pub const CONSOLE_HOST_PASTE_CHUNK_BYTES: usize = 64;

fn console_host_paste(operation: u64, host: u64, argument: u64) -> i64 {
    let desc = ConsoleDesc {
        size: size_of::<ConsoleDesc>() as u64,
        version: 1,
        operation,
        handle: host,
        argument,
        rights: 0,
        reserved: [0; 2],
    };
    // SAFETY: callers below supply only scalars or a live private descriptor.
    unsafe { console_session(&desc) }
}

/// Capture the foreground route before starting asynchronous paste preparation.
pub fn console_host_paste_route(host: u64) -> i64 {
    console_host_paste(CONSOLE_HOST_PASTE_ROUTE, host, 0)
}

/// Reserve a paste position for the captured route and exact validated byte count.
pub fn console_host_paste_begin(host: u64, route: u64, bytes: u64, allow_breaks: bool) -> i64 {
    let desc = [40, 1, route, bytes, u64::from(allow_breaks)];
    console_host_paste(CONSOLE_HOST_PASTE_BEGIN, host, desc.as_ptr() as u64)
}

/// Append one nonempty, scalar-aligned chunk. This can block for reader
/// backpressure. Success accepts exactly text.len() bytes.
pub fn console_host_paste_append(host: u64, transfer: u64, offset: u64, text: &str) -> i64 {
    let desc = [
        48,
        1,
        transfer,
        offset,
        text.as_ptr() as u64,
        text.len() as u64,
    ];
    console_host_paste(CONSOLE_HOST_PASTE_APPEND, host, desc.as_ptr() as u64)
}

/// Expose the final boundary after every declared byte has been accepted.
pub fn console_host_paste_finish(host: u64, transfer: u64) -> i64 {
    console_host_paste(CONSOLE_HOST_PASTE_FINISH, host, transfer)
}

/// Retire the unread text suffix and leave a zero-text cancellation marker.
pub fn console_host_paste_abort(host: u64, transfer: u64) -> i64 {
    console_host_paste(CONSOLE_HOST_PASTE_ABORT, host, transfer)
}

pub fn console_host_set_locks(host: u64, mask: u64) -> i64 {
    let desc = ConsoleDesc {
        size: size_of::<ConsoleDesc>() as u64,
        version: 1,
        operation: CONSOLE_HOST_SET_LOCKS,
        handle: host,
        argument: mask,
        rights: 0,
        reserved: [0; 2],
    };
    // SAFETY: the initialized descriptor stays readable through the call.
    unsafe { console_session(&desc) }
}
pub const CONSOLE_HOST_OUTPUT_BYTES: usize = 256;
/// Flush pending UTF-8, reset the ANSI parser and style, and show the cursor.
pub const CONSOLE_HOST_DRAIN_RESET: u64 = CONSOLE_HOST_OUTPUT_BYTES as u64 + 1;

pub const fn console_geometry(columns: u32, rows: u32) -> u64 {
    columns as u64 | ((rows as u64) << 32)
}

pub const fn console_key(code: u32, value: u32) -> u64 {
    code as u64 | ((value as u64) << 32)
}
pub const INPUT_MANAGE: u64 = 1;
pub const INPUT_DELEGATE: u64 = 8;
pub const INPUT_RAW: u64 = 16;

/// The sole right for a sealed surface attachment. Zero rights return EINVAL.
/// A destination outside the grant's login returns EACCES. Surface producers
/// cannot be attached (EOPNOTSUPP).
pub const SURFACE_READ: u64 = 1;

/// Create a zeroed surface of nonzero page-aligned length in the active login.
/// Handle reservation during termination can return EINVAL.
pub fn surface_create(length: u64) -> i64 {
    // SAFETY: the kernel validates length and authority. No user pointers.
    unsafe { raw(56, 0, length, 0) }
}

/// Acquire the sole writable mapping for the backing. Returns its address,
/// or EBUSY while any previous writer or sealed reader survives.
///
/// # Safety
/// Synchronize ownership of the returned mapping, including seal and release.
pub unsafe fn surface_write(handle: u64) -> i64 {
    // SAFETY: forwards the mapping ownership contract.
    unsafe { raw(56, 1, handle, 0) }
}

/// Revoke the writer and return a sealed read grant. This invalidates the
/// writer address on all CPUs. An error leaves the mapping intact.
/// A wrong-kind handle returns EBADF. Handle reservation during termination
/// can return EINVAL.
///
/// # Safety
/// End all references and userspace writes through the writer before sealing.
pub unsafe fn surface_seal(handle: u64, address: u64) -> i64 {
    // SAFETY: caller guarantees that no live references outlast revocation.
    unsafe { raw(56, 2, handle, address) }
}

/// Map a sealed grant read-only, with the exact page-aligned length expected
/// by the receiver. The mapping pins the grant independently of its handle.
///
/// # Safety
/// End all reads and references before releasing the returned mapping.
pub unsafe fn surface_read(handle: u64, length: u64) -> i64 {
    // SAFETY: forwarding the mapping lifetime obligations.
    unsafe { raw(56, 3, handle, length) }
}

/// Request termination of the exact live process identified by a boot-local
/// PID. The kernel checks the caller's active login and effective principal.
/// A successful return accepts cancellation; wait or observe retirement
/// separately. Target exit can race the request.
pub fn process_terminate(pid: u64) -> i64 {
    // SAFETY: this call only takes integer registers and uses no user pointers.
    unsafe { raw(57, pid, 0, 0) }
}

/// Bootstrap init requests retirement using a pinned WAIT completion handle.
/// Stale completions return ESTALE. Use process_wait to observe retirement.
pub fn service_terminate(completion: u64) -> i64 {
    // SAFETY: native call 57 takes only integer registers.
    unsafe { raw(57, completion, 0, 1) }
}

pub const CRASH_PATH_BYTES: usize = 192;
pub const CRASH_SLOT_BYTES: usize = 2048;
pub const CRASH_SLOTS: u64 = 64;
pub const CRASH_EXCEPTION: u64 = 1;
pub const CRASH_DEMAND_EXHAUSTION: u64 = 2;
pub const CRASH_INVALID_RETURN: u64 = 3;

/// Immutable fault notification with delivery-time monotonic counters.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CrashEvent {
    pub id: u64,
    pub boot: u64,
    pub monotonic_ns: u64,
    pub utc_seconds: u64,
    pub process: u64,
    pub thread: u64,
    pub vector: u64,
    pub instruction: u64,
    pub reason: u64,
    pub dropped: u64,
    pub storage_failures: u64,
    pub path_len: u64,
    pub path_truncated: u64,
    pub sha256: [u8; 32],
    pub path: [u8; CRASH_PATH_BYTES],
    /// Slide applied to the main executable, zero for fixed addresses.
    pub load_bias: u64,
    /// Optional faulting interpreter or library. An all-zero hash means unavailable.
    pub module_bias: u64,
    pub module_sha256: [u8; 32],
}

impl Default for CrashEvent {
    fn default() -> Self {
        Self {
            id: 0,
            boot: 0,
            monotonic_ns: 0,
            utc_seconds: 0,
            process: 0,
            thread: 0,
            vector: 0,
            instruction: 0,
            reason: 0,
            dropped: 0,
            storage_failures: 0,
            path_len: 0,
            path_truncated: 0,
            sha256: [0; 32],
            path: [0; CRASH_PATH_BYTES],
            load_bias: 0,
            module_bias: 0,
            module_sha256: [0; 32],
        }
    }
}
const _: () = assert!(core::mem::size_of::<CrashEvent>() == 376);

/// Copy the oldest notification when ready, leaving it queued. Returns 1
/// after a copy, or 0 when the queue is empty or its oldest record is
/// pending. Failure to queue or read a required main digest counts as a
/// dropped record. A failed module read, or unavailable worker admission
/// with a known main digest, leaves the main record ready with zero module
/// fields and no increment to the dropped count.
pub fn crash_peek(event: &mut CrashEvent) -> i64 {
    // SAFETY: the live exclusive reference covers the synchronous output.
    unsafe {
        raw(
            58,
            0,
            event as *mut CrashEvent as u64,
            core::mem::size_of::<CrashEvent>() as u64,
        )
    }
}

/// Personal copy includes the faulting library or interpreter path suffix.
#[repr(C)]
pub struct PersonalCrash {
    pub event: CrashEvent,
    pub module_len: u64,
    pub module_truncated: u64,
    pub module_path: [u8; CRASH_PATH_BYTES],
}
const _: () = assert!(core::mem::size_of::<PersonalCrash>() == 584);
impl Default for PersonalCrash {
    fn default() -> Self {
        Self {
            event: CrashEvent::default(),
            module_len: 0,
            module_truncated: 0,
            module_path: [0; CRASH_PATH_BYTES],
        }
    }
}

/// Read the oldest acknowledged crash after this event ID for this login
/// and effective principal. Pass zero initially. Returns 1, 0 or negative errno.
pub fn crash_personal(after: u64, event: &mut PersonalCrash) -> i64 {
    // SAFETY: the exclusive destination lives through synchronous copyout.
    unsafe { raw(58, 6, after, event as *mut PersonalCrash as u64) }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CrashRegisters {
    pub rax: u64,
    pub rbx: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub rbp: u64,
    pub rsp: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub flags: u64,
    pub cs: u64,
    pub ss: u64,
    pub error: u64,
    pub address: u64,
}

#[repr(C)]
#[derive(Default)]
pub struct CrashDetails {
    pub personal: PersonalCrash,
    pub registers: CrashRegisters,
}
const _: () = assert!(core::mem::size_of::<CrashDetails>() == 752);

/// Like crash_personal, including the faulting user thread's registers.
pub fn crash_read_details(after: u64, details: &mut CrashDetails) -> i64 {
    // SAFETY: the exclusive destination lives through synchronous copyout.
    unsafe { raw(58, 7, after, details as *mut CrashDetails as u64) }
}

/// Acknowledge the matching head after a successful persistent write.
pub fn crash_ack(event_id: u64) -> i64 {
    // SAFETY: scalar input only.
    unsafe { raw(58, 1, event_id, 0) }
}

/// Assign the first record sequence of this boot, or return the assigned value.
pub fn crash_bind_boot(proposed: u64) -> i64 {
    // SAFETY: scalar input only.
    unsafe { raw(58, 2, proposed, 0) }
}

pub fn crash_read_slot(slot: u64, bytes: &mut [u8; CRASH_SLOT_BYTES]) -> i64 {
    // SAFETY: the live exclusive reference covers the synchronous output.
    unsafe { raw(58, 3, slot, bytes.as_mut_ptr() as u64) }
}

pub fn crash_write_slot(slot: u64, bytes: &[u8; CRASH_SLOT_BYTES]) -> i64 {
    // SAFETY: the live reference covers the synchronous input snapshot.
    unsafe { raw(58, 4, slot, bytes.as_ptr() as u64) }
}

pub fn crash_storage_failed() -> i64 {
    // SAFETY: scalar input only.
    unsafe { raw(58, 5, 0, 0) }
}

/// Call 75. Add an exact signature and absolute launcher path, or remove the
/// signature with None. Administrator only. Returns zero or negative errno.
pub fn format_update(signature: &[u8], launcher: Option<&[u8]>) -> i64 {
    let (operation, path, length) = match launcher {
        Some(path) => (1, path.as_ptr() as u64, path.len() as u64),
        None => (2, 0, 0),
    };
    let descriptor = [
        56,
        1,
        operation,
        signature.as_ptr() as u64,
        signature.len() as u64,
        path,
        length,
    ];
    // SAFETY: the descriptor and counted inputs remain readable through return.
    unsafe { raw(75, descriptor.as_ptr() as u64, 0, 0) }
}

/// Call 76. Read the matched image in a registered launcher. Returns the byte
/// count, zero at EOF or negative errno. Discard output on failure.
pub fn format_read(offset: u64, output: &mut [u8]) -> i64 {
    // SAFETY: the mutable slice exclusively owns the full writable interval.
    unsafe { raw(76, offset, output.as_mut_ptr() as u64, output.len() as u64) }
}

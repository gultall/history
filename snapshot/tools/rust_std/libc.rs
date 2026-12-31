//! Gultall x86-64 mlibc bindings for the pinned sysroot libc crate.
//! Derived with bindgen 0.73.2 from the target headers, with typed macros,
//! wait status helpers, and pointer-width sizes. See docs/M46i-RUST.md.
#![no_core]
#![feature(no_core)]
#![allow(non_camel_case_types, non_upper_case_globals, non_snake_case)]
extern crate rustc_std_workspace_core as core;
pub use core::ffi::*;
use core::prelude::rust_2021::*;
pub type size_t = usize;
pub type ssize_t = isize;
pub type uintptr_t = usize;

pub const PTHREAD_MUTEX_INITIALIZER: pthread_mutex_t = pthread_mutex_t { __opaque: [0; 64] };
pub const PTHREAD_COND_INITIALIZER: pthread_cond_t = pthread_cond_t { __opaque: [0; 64] };

pub fn WEXITSTATUS(s: i32) -> i32 {
    (s >> 8) & 255
}
pub fn WTERMSIG(s: i32) -> i32 {
    s & 127
}
pub fn WSTOPSIG(s: i32) -> i32 {
    WEXITSTATUS(s)
}
pub fn WIFEXITED(s: i32) -> bool {
    WTERMSIG(s) == 0
}
pub fn WIFSIGNALED(s: i32) -> bool {
    (1..127).contains(&WTERMSIG(s))
}
pub fn WIFSTOPPED(s: i32) -> bool {
    s & 255 == 127
}
pub fn WIFCONTINUED(s: i32) -> bool {
    s == 65535
}
pub fn WCOREDUMP(s: i32) -> bool {
    s & 128 != 0
}
pub const WNOHANG: i32 = 1;
pub const EXIT_FAILURE: i32 = 1;
pub const EXIT_SUCCESS: i32 = 0;
pub const SEEK_SET: i32 = 0;
pub const SEEK_CUR: i32 = 1;
pub const SEEK_END: i32 = 2;
pub const _SC_PAGESIZE: i32 = 30;
pub const _SC_GETPW_R_SIZE_MAX: i32 = 70;
pub const STDERR_FILENO: i32 = 2;
pub const STDIN_FILENO: i32 = 0;
pub const STDOUT_FILENO: i32 = 1;
pub const O_ACCMODE: i32 = 2097155;
pub const O_RDONLY: i32 = 0;
pub const O_WRONLY: i32 = 1;
pub const O_RDWR: i32 = 2;
pub const O_CREAT: i32 = 64;
pub const O_EXCL: i32 = 128;
pub const O_TRUNC: i32 = 512;
pub const O_APPEND: i32 = 1024;
pub const O_NONBLOCK: i32 = 2048;
pub const O_CLOEXEC: i32 = 524288;
pub const O_DIRECTORY: i32 = 65536;
pub const O_NOFOLLOW: i32 = 131072;
pub const F_GETFD: i32 = 1;
pub const F_SETFD: i32 = 2;
pub const F_GETFL: i32 = 3;
pub const F_SETFL: i32 = 4;
pub const F_DUPFD_CLOEXEC: i32 = 1030;
pub const FD_CLOEXEC: i32 = 1;
pub const AT_FDCWD: i32 = -100;
pub const AT_SYMLINK_NOFOLLOW: i32 = 256;
pub const AT_REMOVEDIR: i32 = 512;
pub const S_IRUSR: u32 = 256;
pub const S_IWUSR: u32 = 128;
pub const S_IXUSR: u32 = 64;
pub const S_IRGRP: u32 = 32;
pub const S_IWGRP: u32 = 16;
pub const S_IXGRP: u32 = 8;
pub const S_IROTH: u32 = 4;
pub const S_IWOTH: u32 = 2;
pub const S_IXOTH: u32 = 1;
pub const S_ISUID: u32 = 2048;
pub const S_ISGID: u32 = 1024;
pub const S_ISVTX: u32 = 512;
pub const S_IFMT: u32 = 61440;
pub const S_IFBLK: u32 = 24576;
pub const S_IFCHR: u32 = 8192;
pub const S_IFIFO: u32 = 4096;
pub const S_IFREG: u32 = 32768;
pub const S_IFDIR: u32 = 16384;
pub const S_IFLNK: u32 = 40960;
pub const S_IFSOCK: u32 = 49152;
pub const UTIME_OMIT: i32 = 1073741822;
pub const SIGABRT: i32 = 6;
pub const SIGFPE: i32 = 8;
pub const SIGILL: i32 = 4;
pub const SIGINT: i32 = 2;
pub const SIGSEGV: i32 = 11;
pub const SIGTERM: i32 = 15;
pub const SIGPROF: i32 = 27;
pub const SIGIO: i32 = 29;
pub const SIGHUP: i32 = 1;
pub const SIGQUIT: i32 = 3;
pub const SIGTRAP: i32 = 5;
pub const SIGBUS: i32 = 7;
pub const SIGKILL: i32 = 9;
pub const SIGUSR1: i32 = 10;
pub const SIGUSR2: i32 = 12;
pub const SIGPIPE: i32 = 13;
pub const SIGALRM: i32 = 14;
pub const SIGCHLD: i32 = 17;
pub const SIGCONT: i32 = 18;
pub const SIGSTOP: i32 = 19;
pub const SIGTSTP: i32 = 20;
pub const SIGTTIN: i32 = 21;
pub const SIGTTOU: i32 = 22;
pub const SIGURG: i32 = 23;
pub const SIGXCPU: i32 = 24;
pub const SIGXFSZ: i32 = 25;
pub const SIGVTALRM: i32 = 26;
pub const SIGWINCH: i32 = 28;
pub const SIGSYS: i32 = 31;
pub const CLOCK_REALTIME: i32 = 0;
pub const CLOCK_MONOTONIC: i32 = 1;
pub const PTHREAD_MUTEX_NORMAL: i32 = 0;
pub const PTHREAD_STACK_MIN: usize = 16384;
pub const DT_UNKNOWN: u8 = 0;
pub const DT_FIFO: u8 = 1;
pub const DT_CHR: u8 = 2;
pub const DT_DIR: u8 = 4;
pub const DT_BLK: u8 = 6;
pub const DT_REG: u8 = 8;
pub const DT_LNK: u8 = 10;
pub const DT_SOCK: u8 = 12;
pub const EPERM: i32 = 1;
pub const ENOENT: i32 = 2;
pub const EINTR: i32 = 4;
pub const EIO: i32 = 5;
pub const E2BIG: i32 = 7;
pub const EBADF: i32 = 9;
pub const EAGAIN: i32 = 11;
pub const ENOMEM: i32 = 12;
pub const EACCES: i32 = 13;
pub const EBUSY: i32 = 16;
pub const EEXIST: i32 = 17;
pub const EXDEV: i32 = 18;
pub const ENOTDIR: i32 = 20;
pub const EISDIR: i32 = 21;
pub const EINVAL: i32 = 22;
pub const ENFILE: i32 = 23;
pub const EMFILE: i32 = 24;
pub const ETXTBSY: i32 = 26;
pub const EFBIG: i32 = 27;
pub const ENOSPC: i32 = 28;
pub const ESPIPE: i32 = 29;
pub const EROFS: i32 = 30;
pub const EMLINK: i32 = 31;
pub const EPIPE: i32 = 32;
pub const ERANGE: i32 = 34;
pub const EDEADLK: i32 = 35;
pub const ENAMETOOLONG: i32 = 36;
pub const ENOSYS: i32 = 38;
pub const ENOTEMPTY: i32 = 39;
pub const ELOOP: i32 = 40;
pub const EWOULDBLOCK: i32 = 11;
pub const EOPNOTSUPP: i32 = 95;
pub const EADDRINUSE: i32 = 98;
pub const EADDRNOTAVAIL: i32 = 99;
pub const ENETDOWN: i32 = 100;
pub const ENETUNREACH: i32 = 101;
pub const ECONNABORTED: i32 = 103;
pub const ECONNRESET: i32 = 104;
pub const ENOTCONN: i32 = 107;
pub const ETIMEDOUT: i32 = 110;
pub const ECONNREFUSED: i32 = 111;
pub const EHOSTUNREACH: i32 = 113;
pub const EINPROGRESS: i32 = 115;
pub const ESTALE: i32 = 116;
pub const EDQUOT: i32 = 122;
unsafe extern "C" {
    pub fn calloc(__count: usize, __size: usize) -> *mut c_void;
    pub fn free(__pointer: *mut c_void);
    pub fn malloc(__size: usize) -> *mut c_void;
    pub fn realloc(__pointer: *mut c_void, __size: usize) -> *mut c_void;
    pub fn posix_memalign(__out: *mut *mut c_void, __alignment: usize, __size: usize) -> c_int;
    pub fn abort() -> !;
    pub fn exit(__status: c_int) -> !;
    pub fn getenv(__name: *const c_char) -> *mut c_char;
    pub fn setenv(__name: *const c_char, __value: *const c_char, __overwrite: c_int) -> c_int;
    pub fn unsetenv(__name: *const c_char) -> c_int;
    pub fn realpath(__path: *const c_char, __out: *mut c_char) -> *mut c_char;
}
pub type __mlibc_uint64 = c_ulong;
pub type __mlibc_int64 = c_long;
pub type __mlibc_uintptr = usize;
pub type __mlibc_size = usize;
pub type off_t = __mlibc_int64;
unsafe extern "C" {
    pub fn rename(__old_path: *const c_char, __new_path: *const c_char) -> c_int;
    pub fn renameat(
        __olddirfd: c_int,
        __old_path: *const c_char,
        __newdirfd: c_int,
        __new_path: *const c_char,
    ) -> c_int;
}
pub type uid_t = c_uint;
pub type gid_t = c_uint;
pub type pid_t = c_int;
unsafe extern "C" {
    pub fn chdir(__path: *const c_char) -> c_int;
    pub fn chown(__path: *const c_char, __uid: uid_t, __gid: gid_t) -> c_int;
    pub fn close(__fd: c_int) -> c_int;
    pub fn dup2(__src_fd: c_int, __dest_fd: c_int) -> c_int;
    pub fn fchown(__fd: c_int, __uid: uid_t, __gid: gid_t) -> c_int;
    pub fn fsync(__fd: c_int) -> c_int;
    pub fn ftruncate(__fd: c_int, __size: off_t) -> c_int;
    pub fn getcwd(__buffer: *mut c_char, __size: usize) -> *mut c_char;
    pub fn getpid() -> pid_t;
    pub fn getppid() -> pid_t;
    pub fn getuid() -> uid_t;
    pub fn isatty(__fd: c_int) -> c_int;
    pub fn lchown(__path: *const c_char, __uid: uid_t, __gid: gid_t) -> c_int;
    pub fn linkat(
        __olddirfd: c_int,
        __oldpath: *const c_char,
        __newdirfd: c_int,
        __newpath: *const c_char,
        __flags: c_int,
    ) -> c_int;
    pub fn lseek(__fd: c_int, __offset: off_t, __whence: c_int) -> off_t;
    pub fn pipe(__pipefd: *mut c_int) -> c_int;
    pub fn pread(__fd: c_int, __buf: *mut c_void, __size: usize, __offset: off_t) -> isize;
    pub fn pwrite(__fd: c_int, __buf: *const c_void, __size: usize, __offset: off_t) -> isize;
    pub fn read(__fd: c_int, __buffer: *mut c_void, __size: usize) -> isize;
    pub fn readlink(__path: *const c_char, __buf: *mut c_char, __size: usize) -> isize;
    pub fn rmdir(__path: *const c_char) -> c_int;
    pub fn symlink(__target: *const c_char, __linkpath: *const c_char) -> c_int;
    pub fn sysconf(__name: c_int) -> c_long;
    pub fn unlink(__path: *const c_char) -> c_int;
    pub fn unlinkat(__dirfd: c_int, __path: *const c_char, __flags: c_int) -> c_int;
    pub fn write(__fd: c_int, __buffer: *const c_void, __size: usize) -> isize;
    pub fn chroot(__path: *const c_char) -> c_int;
    pub fn pipe2(__pipefd: *mut c_int, __flags: c_int) -> c_int;
}
pub type mode_t = c_uint;
pub type dev_t = __mlibc_uint64;
pub type ino_t = __mlibc_uint64;
pub type blksize_t = c_long;
pub type blkcnt_t = __mlibc_int64;
pub type nlink_t = c_ulong;
pub type time_t = __mlibc_int64;
#[repr(C)]
#[derive(Copy, Clone, Default)]
pub struct timespec {
    pub tv_sec: time_t,
    pub tv_nsec: c_long,
}
#[repr(C)]
#[derive(Copy, Clone)]
pub struct stat {
    pub st_dev: dev_t,
    pub st_ino: ino_t,
    pub st_nlink: nlink_t,
    pub st_mode: mode_t,
    pub st_uid: uid_t,
    pub st_gid: gid_t,
    pub __pad0: c_uint,
    pub st_rdev: dev_t,
    pub st_size: off_t,
    pub st_blksize: blksize_t,
    pub st_blocks: blkcnt_t,
    pub st_atim: timespec,
    pub st_mtim: timespec,
    pub st_ctim: timespec,
    pub __unused: [c_long; 3usize],
}
unsafe extern "C" {
    pub fn chmod(__pathname: *const c_char, __mode: mode_t) -> c_int;
    pub fn fchmod(__fd: c_int, __mode: mode_t) -> c_int;
    pub fn __gultall_fchmod_clear_world(fd: c_int) -> c_int;
    pub fn fchmodat(
        __fd: c_int,
        __pathname: *const c_char,
        __mode: mode_t,
        __flags: c_int,
    ) -> c_int;
    pub fn fstat(__fd: c_int, __result: *mut stat) -> c_int;
    pub fn futimens(__fd: c_int, __times: *const timespec) -> c_int;
    pub fn lstat(__pathname: *const c_char, __buf: *mut stat) -> c_int;
    pub fn mkdir(__pathname: *const c_char, __mode: mode_t) -> c_int;
    pub fn mkfifo(__pathname: *const c_char, __mode: mode_t) -> c_int;
    pub fn stat(__pathname: *const c_char, __buf: *mut stat) -> c_int;
    pub fn utimensat(
        __dirfd: c_int,
        __pathname: *const c_char,
        __times: *const timespec,
        __flags: c_int,
    ) -> c_int;
}
#[repr(C)]
#[derive(Copy, Clone)]
pub struct iovec {
    pub iov_base: *mut c_void,
    pub iov_len: __mlibc_size,
}
unsafe extern "C" {
    pub fn fcntl(__fd: c_int, __command: c_int, ...) -> c_int;
    pub fn open(__path: *const c_char, __flags: c_int, ...) -> c_int;
    pub fn openat(__dirfd: c_int, __path: *const c_char, __flags: c_int, ...) -> c_int;
}
pub type clockid_t = c_int;
#[repr(C)]
#[derive(Debug)]
pub struct __mlibc_thread_data {
    _unused: [u8; 0],
}
pub type pthread_t = *mut __mlibc_thread_data;
#[repr(C)]
#[derive(Copy, Clone)]
pub struct sigset_t {
    pub __sig: [c_ulong; 16usize],
}
#[repr(C)]
#[derive(Copy, Clone)]
pub struct pthread_attr_t {
    pub __heap_ptr: *mut c_void,
}
pub type __sighandler = Option<unsafe extern "C" fn(arg1: c_int)>;
unsafe extern "C" {
    pub fn sigemptyset(__sigset: *mut sigset_t) -> c_int;
    pub fn sigaddset(__sigset: *mut sigset_t, __sig: c_int) -> c_int;
    pub fn signal(__sig: c_int, __handler: __sighandler) -> __sighandler;
    pub fn killpg(__pgrp: pid_t, __sig: c_int) -> c_int;
    pub fn kill(__pid: pid_t, __number: c_int) -> c_int;
    pub fn sched_yield() -> c_int;
    pub fn nanosleep(__req: *const timespec, __rem: *mut timespec) -> c_int;
    pub fn clock_gettime(__clockid: clockid_t, __res: *mut timespec) -> c_int;
}
#[repr(C)]
#[repr(align(8))]
#[derive(Copy, Clone)]
pub struct pthread_cond_t {
    pub __opaque: [c_char; 64usize],
}
#[repr(C)]
#[derive(Copy, Clone)]
pub struct pthread_condattr_t {
    pub __heap_ptr: *mut c_void,
}
pub type pthread_key_t = __mlibc_uintptr;
#[repr(C)]
#[repr(align(8))]
#[derive(Copy, Clone)]
pub struct pthread_mutex_t {
    pub __opaque: [c_char; 64usize],
}
#[repr(C)]
#[derive(Copy, Clone)]
pub struct pthread_mutexattr_t {
    pub __heap_ptr: *mut c_void,
}
unsafe extern "C" {
    pub fn pthread_attr_init(__attr: *mut pthread_attr_t) -> c_int;
    pub fn pthread_attr_destroy(__attr: *mut pthread_attr_t) -> c_int;
    pub fn pthread_attr_setstacksize(__attr: *mut pthread_attr_t, __stacksize: usize) -> c_int;
    pub fn pthread_create(
        __thrd: *mut pthread_t,
        __attr: *const pthread_attr_t,
        __fn: Option<unsafe extern "C" fn(__arg: *mut c_void) -> *mut c_void>,
        __arg: *mut c_void,
    ) -> c_int;
    pub fn pthread_join(__thrd: pthread_t, __res: *mut *mut c_void) -> c_int;
    pub fn pthread_detach(__thrd: pthread_t) -> c_int;
    pub fn pthread_key_create(
        __key: *mut pthread_key_t,
        __destructor: Option<unsafe extern "C" fn(__data: *mut c_void)>,
    ) -> c_int;
    pub fn pthread_key_delete(__key: pthread_key_t) -> c_int;
    pub fn pthread_setspecific(__key: pthread_key_t, __data: *const c_void) -> c_int;
    pub fn pthread_mutexattr_init(__attr: *mut pthread_mutexattr_t) -> c_int;
    pub fn pthread_mutexattr_destroy(__attr: *mut pthread_mutexattr_t) -> c_int;
    pub fn pthread_mutexattr_settype(__attr: *mut pthread_mutexattr_t, __type: c_int) -> c_int;
    pub fn pthread_mutex_init(
        __mtx: *mut pthread_mutex_t,
        __attr: *const pthread_mutexattr_t,
    ) -> c_int;
    pub fn pthread_mutex_destroy(__mtx: *mut pthread_mutex_t) -> c_int;
    pub fn pthread_mutex_lock(__mtx: *mut pthread_mutex_t) -> c_int;
    pub fn pthread_mutex_trylock(__mtx: *mut pthread_mutex_t) -> c_int;
    pub fn pthread_mutex_unlock(__mtx: *mut pthread_mutex_t) -> c_int;
    pub fn pthread_condattr_init(__attr: *mut pthread_condattr_t) -> c_int;
    pub fn pthread_condattr_destroy(__attr: *mut pthread_condattr_t) -> c_int;
    pub fn pthread_condattr_setclock(
        __attr: *mut pthread_condattr_t,
        __clockid: clockid_t,
    ) -> c_int;
    pub fn pthread_cond_init(
        __cond: *mut pthread_cond_t,
        __attr: *const pthread_condattr_t,
    ) -> c_int;
    pub fn pthread_cond_destroy(__cond: *mut pthread_cond_t) -> c_int;
    pub fn pthread_cond_wait(__cond: *mut pthread_cond_t, __mtx: *mut pthread_mutex_t) -> c_int;
    pub fn pthread_cond_timedwait(
        __cond: *mut pthread_cond_t,
        __mtx: *mut pthread_mutex_t,
        __abs_timeout: *const timespec,
    ) -> c_int;
    pub fn pthread_cond_signal(__cond: *mut pthread_cond_t) -> c_int;
    pub fn pthread_cond_broadcast(__cond: *mut pthread_cond_t) -> c_int;
}
pub type reclen_t = c_ushort;
#[repr(C)]
#[derive(Copy, Clone)]
pub struct dirent {
    pub d_ino: ino_t,
    pub d_off: off_t,
    pub d_reclen: reclen_t,
    pub d_type: c_uchar,
    pub d_name: [c_char; 256usize],
}
#[repr(C)]
#[derive(Copy, Clone)]
pub struct __mlibc_dir_struct {
    pub __handle: c_int,
    pub __ent_next: __mlibc_size,
    pub __ent_limit: __mlibc_size,
    pub __ent_buffer: [c_char; 2048usize],
    pub __current: dirent,
    pub __seek_offset: c_long,
}
pub type DIR = __mlibc_dir_struct;
unsafe extern "C" {
    pub fn closedir(__dirp: *mut DIR) -> c_int;
    pub fn dirfd(__dirp: *mut DIR) -> c_int;
    pub fn fdopendir(__fd: c_int) -> *mut DIR;
    pub fn opendir(__pathname: *const c_char) -> *mut DIR;
    pub fn readdir(__dirp: *mut DIR) -> *mut dirent;
    pub fn readv(__fd: c_int, __iov: *const iovec, __iovcnt: c_int) -> isize;
    pub fn writev(__fd: c_int, __iov: *const iovec, __iovcnt: c_int) -> isize;
    pub fn waitpid(__pid: pid_t, __status: *mut c_int, __flags: c_int) -> pid_t;
}
#[repr(C)]
#[derive(Copy, Clone)]
pub struct passwd {
    pub pw_name: *mut c_char,
    pub pw_passwd: *mut c_char,
    pub pw_uid: uid_t,
    pub pw_gid: gid_t,
    pub pw_gecos: *mut c_char,
    pub pw_dir: *mut c_char,
    pub pw_shell: *mut c_char,
}
unsafe extern "C" {
    pub fn getpwuid_r(
        __uid: uid_t,
        __ret: *mut passwd,
        __buf: *mut c_char,
        __buflen: usize,
        __res: *mut *mut passwd,
    ) -> c_int;
}
#[repr(C)]
#[derive(Copy, Clone)]
pub struct posix_spawnattr_t {
    pub __heap_ptr: *mut c_void,
}
#[repr(C)]
#[derive(Copy, Clone)]
pub struct posix_spawn_file_actions_t {
    pub __heap_ptr: *mut c_void,
}
unsafe extern "C" {
    pub fn posix_spawn(
        __pid: *mut pid_t,
        __path: *const c_char,
        __file_actions: *const posix_spawn_file_actions_t,
        __attrs: *const posix_spawnattr_t,
        __argv: *const *mut c_char,
        __envp: *const *mut c_char,
    ) -> c_int;
    pub fn posix_spawn_file_actions_init(__file_actions: *mut posix_spawn_file_actions_t) -> c_int;
    pub fn posix_spawn_file_actions_destroy(
        __file_actions: *mut posix_spawn_file_actions_t,
    ) -> c_int;
    pub fn posix_spawn_file_actions_adddup2(
        __file_actions: *mut posix_spawn_file_actions_t,
        __fildes: c_int,
        __newfildes: c_int,
    ) -> c_int;
    pub fn posix_spawn_file_actions_addchdir(
        __file_actions: *mut posix_spawn_file_actions_t,
        __path: *const c_char,
    ) -> c_int;
    pub fn posix_spawnp(
        __pid: *mut pid_t,
        __file: *const c_char,
        __file_actions: *const posix_spawn_file_actions_t,
        __attrp: *const posix_spawnattr_t,
        __argv: *const *mut c_char,
        __envp: *const *mut c_char,
    ) -> c_int;
}

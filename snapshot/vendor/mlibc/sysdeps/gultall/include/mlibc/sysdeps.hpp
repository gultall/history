#pragma once

#include <mlibc/sysdep-signatures.hpp>

namespace mlibc {
#if defined(MLIBC_GULTALL_SHARED_RTLD)
struct GultallSysdepTags :
    LibcPanic, LibcLog, TcbSet, AnonAllocate, AnonFree, Exit,
    FutexWake, FutexWait, VmMap, VmUnmap, VmProtect {};
#else
struct GultallSysdepTags :
    LibcPanic, LibcLog, Isatty, Write, TcbSet, AnonAllocate, AnonFree,
    Seek, Exit, Close, FutexWake, FutexWait, Read, Open, VmMap, VmUnmap, VmProtect, ClockGet,
    Sleep, Readlink, Symlink, Rename, GetCwd, Chdir, Realpath, OpenDir, ReadEntries, Stat, Utimensat,
    Pipe, Dup, Dup2, Fcntl, ThreadCreateNative, ThreadJoinNative, ThreadDetachNative, ThreadExit,
    HostedStartup, SpawnNative, GetPid, Waitpid, Access, Mkdir, Rmdir, Unlinkat, Chmod, Fchmod, Ftruncate,
    Pread, Pwrite, Msync {};
#endif
template<typename Tag>
using Sysdeps = SysdepOf<GultallSysdepTags, Tag>;
struct SysdepTraits {
    static constexpr bool usesRtNetlink = false;
};
}

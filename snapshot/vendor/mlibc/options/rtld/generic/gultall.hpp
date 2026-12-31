// The C shims use the public Gultall syscall SDK.
#pragma once

#include <stddef.h>
#include <stdint.h>

inline constexpr uintptr_t atGultallStartup = 0x504f0001;
inline constexpr uintptr_t atGultallExecBias = 0x504f0002;

struct GultallStartup {
	uint64_t size, version, flags, nativeStartup;
	uint64_t mainFilesystem, mainInode, interpreterFilesystem, interpreterInode;
	uint64_t stackBase, stackSize;
};
static_assert(sizeof(GultallStartup) == 80);

struct GultallImageMap {
	uint64_t size, version, base, bytes, bias, phdr, phnum, phent;
	uint64_t filesystem, inode, path, pathCapacity, pathBytes;
};
static_assert(sizeof(GultallImageMap) == 104);

extern "C" int64_t pd_image_map(const char *, size_t, uintptr_t, uint64_t, void *);
extern "C" int64_t pd_native_mprotect(uintptr_t, size_t, uint64_t, uint64_t);
extern "C" int64_t pd_native_munmap(uintptr_t, size_t);
extern "C" void pd_native_stderr(const char *);
extern "C" void __gultall_rtld_set_diagnostic(void (*)(const char *));

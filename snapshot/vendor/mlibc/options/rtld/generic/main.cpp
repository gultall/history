
#include <elf.h>
#include <link.h>

#include <frg/manual_box.hpp>
#include <frg/scope_exit.hpp>
#include <limits.h>
#include <frg/small_vector.hpp>
#include <frg/optional.hpp>
#include <frg/string.hpp>

#include <abi-bits/auxv.h>
#include <mlibc/all-sysdeps.hpp>
#include <mlibc/debug.hpp>
#include <mlibc/dlapi.hpp>
#include <mlibc/rtld-config.hpp>
#include <mlibc/rtld-abi.hpp>
#include <mlibc/stack_protector.hpp>
#include <internal-config.h>
#include <abi-bits/auxv.h>

#include "elf.hpp"
#include "linker.hpp"
#ifdef MLIBC_GULTALL_SHARED_RTLD
#include "gultall.hpp"
#endif

#if __MLIBC_POSIX_OPTION
#include <dlfcn.h>
#endif

#define HIDDEN  __attribute__((__visibility__("hidden")))
#define EXPORT  __attribute__((__visibility__("default")))

#ifndef MLIBC_STATIC_BUILD
extern HIDDEN void *_GLOBAL_OFFSET_TABLE_[];
extern HIDDEN elf_dyn _DYNAMIC[];
#endif

namespace mlibc {
	// Declared in options/internal/mlibc/tcb.hpp.
	bool tcb_available_flag = false;
} // namespace mlibc

mlibc::RtldConfig rtldConfig = {
	// set automatically when AT_SECURE is passed by the kernel
	// disables LD_LIBRARY_PATH and LD_PRELOAD
	.secureRequired = false,
	// set to enable rtld logging, also can be enabled by environment variables:
	.debug = false, // MLIBC_RTLD_DEBUG=1
	.debugVerbose = false // MLIBC_RTLD_DEBUG_VERBOSE=1
};

uintptr_t *entryStack;
static constinit Tcb earlyTcb{};
frg::manual_box<ObjectRepository> initialRepository;
frg::manual_box<Scope> globalScope;

frg::manual_box<RuntimeTlsMap> runtimeTlsMap;
frg::manual_box<FutexLock> runtimeTlsMapLock;

// We use a small vector to avoid memory allocation for the default library paths
frg::manual_box<frg::small_vector<frg::string_view, MLIBC_NUM_DEFAULT_LIBRARY_PATHS, MemoryAllocator>> libraryPaths;

frg::manual_box<frg::vector<frg::string_view, MemoryAllocator>> preloads;

static SharedObject *executableSO;
#ifdef MLIBC_GULTALL_SHARED_RTLD
static SharedObject *hostedLibc;

[[noreturn]] static void startupError(const char *message) {
	pd_native_stderr(message);
	mlibc::sysdep<Exit>(127);
	__builtin_unreachable();
}

static uintptr_t initialAux(uintptr_t *stack, uintptr_t type) {
	auto cursor = stack + 2 + *stack;
	while (*cursor)
		++cursor;
	for (++cursor; *cursor; cursor += 2)
		if (*cursor == type)
			return cursor[1];
	return 0;
}
#endif
static uintptr_t vdsoBase = 0;
extern HIDDEN char __ehdr_start[];

// Global debug interface variable
DebugInterface globalDebugInterface;

#ifndef MLIBC_STATIC_BUILD

// Use a PC-relative instruction sequence to find our runtime load address.
uintptr_t getLdsoBase() {
#if defined(__x86_64__) || defined(__i386__) || defined(__aarch64__) || defined(__m68k__) || defined(__loongarch64)
	// On x86_64, the first GOT entry holds the link-time address of _DYNAMIC.
	// TODO: This isn't guaranteed on AArch64, so this might fail with some linkers.
	auto linktime_dynamic = reinterpret_cast<uintptr_t>(_GLOBAL_OFFSET_TABLE_[0]);
	auto runtime_dynamic = reinterpret_cast<uintptr_t>(_DYNAMIC);
	return runtime_dynamic - linktime_dynamic;
#elif defined(__riscv)
	return reinterpret_cast<uintptr_t>(&__ehdr_start);
#else
	#error Unknown architecture!
#endif
}

#if !defined(__m68k__)
// Relocates the dynamic linker (i.e. this DSO) itself.
// Assumptions:
// - There are no references to external symbols.
// Note that this code is fragile in the sense that it must not contain relocations itself.
// TODO: Use tooling to verify this at compile time.
#ifdef MLIBC_GULTALL_SHARED_RTLD
extern "C" void relocateSelf(uintptr_t *entryStack) {
#else
extern "C" void relocateSelf() {
#endif
	size_t rela_offset = 0;
	size_t rela_size = 0;
	size_t rel_offset = 0;
	size_t rel_size = 0;
	size_t relr_offset = 0;
	size_t relr_size = 0;
	for(size_t i = 0; _DYNAMIC[i].d_tag != DT_NULL; i++) {
		auto ent = &_DYNAMIC[i];
		switch(ent->d_tag) {
		case DT_REL: rel_offset = ent->d_un.d_ptr; break;
		case DT_RELSZ: rel_size = ent->d_un.d_val; break;
		case DT_RELA: rela_offset = ent->d_un.d_ptr; break;
		case DT_RELASZ: rela_size = ent->d_un.d_val; break;
		case DT_RELR: relr_offset = ent->d_un.d_ptr; break;
		case DT_RELRSZ: relr_size = ent->d_un.d_val; break;
		}
	}

#ifdef MLIBC_GULTALL_SHARED_RTLD
	auto ldso_base = initialAux(entryStack, AT_BASE);
	if (!ldso_base || rel_size || relr_size)
		__builtin_trap();
#else
	auto ldso_base = getLdsoBase();
#endif

	for(size_t disp = 0; disp < rela_size; disp += sizeof(elf_rela)) {
		auto reloc = reinterpret_cast<elf_rela *>(ldso_base + rela_offset + disp);

		auto type = ELF_R_TYPE(reloc->r_info);
		if(ELF_R_SYM(reloc->r_info))
			__builtin_trap();

		auto p = reinterpret_cast<uint64_t *>(ldso_base + reloc->r_offset);
		switch(type) {
		case R_RELATIVE:
			*p = ldso_base + reloc->r_addend;
			break;
		default:
			__builtin_trap();
		}
	}

	for(size_t disp = 0; disp < rel_size; disp += sizeof(elf_rel)) {
		auto reloc = reinterpret_cast<elf_rel *>(ldso_base + rel_offset + disp);

		auto type = ELF_R_TYPE(reloc->r_info);
		if(ELF_R_SYM(reloc->r_info))
			__builtin_trap();

		auto p = reinterpret_cast<uint64_t *>(ldso_base + reloc->r_offset);
		switch(type) {
		case R_RELATIVE:
			*p += ldso_base;
			break;
		default:
			__builtin_trap();
		}
	}

	elf_addr *addr = nullptr;
	for(size_t disp = 0; disp < relr_size; disp += sizeof(elf_relr)) {
		auto entry = *(elf_relr *)(ldso_base + relr_offset + disp);

		// Even entry indicates the beginning address.
		if(!(entry & 1)) {
			addr = (elf_addr *)(ldso_base + entry);
			__ensure(addr);
			*addr++ += ldso_base;
		}else {
			// Odd entry indicates entry is a bitmap of the subsequent locations to be relocated.

			// The first bit of an entry is always a marker about whether the entry is an address or a bitmap,
			// discard it.
			entry >>= 1;

			for(int i = 0; entry; ++i) {
				if(entry & 1) {
					addr[i] += ldso_base;
				}
				entry >>= 1;
			}

			// Each entry describes at max 63 (on 64bit) or 31 (on 32bit) subsequent locations.
			addr += CHAR_BIT * sizeof(elf_relr) - 1;
		}
	}
}
#else
// m68k needs a tighter relocation function to avoid itself relying on the GOT.
extern "C" void relocateSelf68k(elf_dyn *dynamic, uintptr_t ldso_base) {
	size_t rela_offset = 0;
	size_t rela_size = 0;
	for(size_t i = 0; dynamic[i].d_tag != DT_NULL; i++) {
		auto ent = &dynamic[i];
		switch(ent->d_tag) {
		case DT_RELA: rela_offset = ent->d_un.d_ptr; break;
		case DT_RELASZ: rela_size = ent->d_un.d_val; break;
		}
	}

	for(size_t disp = 0; disp < rela_size; disp += sizeof(elf_rela)) {
		auto reloc = reinterpret_cast<elf_rela *>(ldso_base + rela_offset + disp);
		auto type = ELF_R_TYPE(reloc->r_info);

		auto p = reinterpret_cast<uintptr_t *>(ldso_base + reloc->r_offset);
		switch(type) {
		case R_NONE:
			break;

		case R_RELATIVE:
			*p = ldso_base + reloc->r_addend;
			break;
		default: {
			__builtin_trap();
		}
		}
	}
}
#endif // !defined(__m68k__)
#endif

extern "C" void *lazyRelocate(SharedObject *object, unsigned int rel_index) {
	__ensure(object->lazyExplicitAddend);
	auto reloc = (elf_rela *)(object->baseAddress + object->lazyRelocTableOffset
			+ rel_index * sizeof(elf_rela));
	auto type = ELF_R_TYPE(reloc->r_info);
	auto symbol_index = ELF_R_SYM(reloc->r_info);

	__ensure(type == R_X86_64_JUMP_SLOT);
	__ensure(ELF_CLASS == ELFCLASS64);

	auto [sym, ver] = object->getSymbolByIndex(symbol_index);
	auto p = Scope::resolveGlobalOrLocal(*globalScope, object->localScope, sym.getString(), object->objectRts, 0, ver);
	if(!p)
		mlibc::panicLogger() << "Unresolved JUMP_SLOT symbol" << frg::endlog;

	//mlibc::infoLogger() << "Lazy relocation to " << symbol_str
	//		<< " resolved to " << pointer << frg::endlog;

	*(uint64_t *)(object->baseAddress + reloc->r_offset) = p->virtualAddress();
	return (void *)p->virtualAddress();
}

extern "C" [[ gnu::visibility("default") ]] void *__rtld_allocateTcb() {
	auto tcb = allocateTcb();
	if(!tcb)
		return nullptr;
	initTlsObjects(tcb, globalScope->_objects, false);
	return tcb;
}

extern "C" {
	[[ gnu::visibility("hidden") ]] void dl_debug_state() {
		// This function is used to signal changes in the debugging link map,
		// GDB just sets a breakpoint on this function and we can call it
		// everytime we update the link map. We don't need to implement
		// anything besides defining and calling it.
	}
}

extern "C" [[gnu::alias("dl_debug_state"), gnu::visibility("default")]] void _dl_debug_state() noexcept;

// This symbol can be used by GDB to find the global interface structure
[[ gnu::visibility("default") ]] DebugInterface *_dl_debug_addr = &globalDebugInterface;

namespace {

frg::vector<frg::string_view, MemoryAllocator> parseList(frg::string_view paths, frg::string_view separators) {
	frg::vector<frg::string_view, MemoryAllocator> list{getAllocator()};

	size_t p = 0;
	while(p < paths.size()) {
		size_t s; // Offset of next colon or end of string.
		if(size_t cs = paths.find_first_of(separators, p); cs != size_t(-1)) {
			s = cs;
		}else{
			s = paths.size();
		}

		auto path = paths.sub_string(p, s - p);
		p = s + 1;

		if(path.size() == 0)
			continue;

		if(path.ends_with("/")) {
			size_t i = path.size() - 1;
			while(i > 0 && path[i] == '/')
				i--;
			path = path.sub_string(0, i + 1);
		}

		if(path == "/")
			path = "";

		list.push_back(path);
	}

	return list;
}

void setupVdso(uintptr_t vdsoBase) {
	auto vdso_header = reinterpret_cast<elf_ehdr *>(vdsoBase);
	auto vdso_phdrs = reinterpret_cast<void *>(vdsoBase + vdso_header->e_phoff);
	elf_dyn *vdso_dynamic = nullptr;
	uintptr_t actual_base = 0;
	bool found_load = false;

	for (size_t i = 0; i < vdso_header->e_phnum; i++) {
		auto phdr = reinterpret_cast<elf_phdr *>(
		    vdsoBase + vdso_header->e_phoff + i * vdso_header->e_phentsize
		);
		if (phdr->p_type == PT_LOAD) {
			actual_base = vdsoBase - phdr->p_vaddr + phdr->p_offset;
			found_load = true;
		}

		if (phdr->p_type == PT_DYNAMIC)
			vdso_dynamic = reinterpret_cast<elf_dyn *>(vdsoBase + phdr->p_offset);
	}

	if (!found_load || !vdso_dynamic)
		return;

	const char *vdso_strtab = nullptr;
	size_t vdso_soname_offset = 0;

	for (auto dyn = vdso_dynamic; dyn->d_tag != DT_NULL; dyn++) {
		switch (dyn->d_tag) {
		case DT_STRTAB:
			vdso_strtab = reinterpret_cast<const char *>(actual_base + dyn->d_un.d_ptr);
			break;
		case DT_SONAME:
			vdso_soname_offset = dyn->d_un.d_val;
			break;
		}
	}

	if (!vdso_strtab)
		return;

	auto vdso_soname = &vdso_strtab[vdso_soname_offset];

	if (rtldConfig.debug) {
		mlibc::infoLogger() << "rtld: vDSO base:   " << (void*)vdsoBase << frg::endlog;
		mlibc::infoLogger() << "rtld: vDSO actual: " << (void*)actual_base << frg::endlog;
		mlibc::infoLogger() << "rtld: vDSO name:   " << vdso_soname << frg::endlog;
	}

	auto vdso = initialRepository->injectObjectFromDts(vdso_soname,
		frg::string<MemoryAllocator> { getAllocator() }, actual_base, vdso_dynamic, 1);
	vdso->phdrPointer = vdso_phdrs;
	vdso->phdrCount = vdso_header->e_phnum;
	vdso->phdrEntrySize = vdso_header->e_phentsize;
}

} // namespace

#ifndef MLIBC_STATIC_BUILD
static constexpr uint64_t supportedDtFlags = DF_BIND_NOW;
static constexpr uint64_t supportedDtFlags1 = DF_1_NOW;
#endif

#ifdef MLIBC_GULTALL_SHARED_RTLD
static FutexLock loaderStateLock;
static bool loaderBusy;
static bool loaderExiting;
static uint64_t loaderAdds;
static uint64_t loaderSubs;
static uintptr_t nextHandle = 1;

struct LoaderHandle {
	uintptr_t token;
	SharedObject *object;
};
static frg::manual_box<frg::vector<LoaderHandle, MemoryAllocator>> loaderHandles;

static void setRtldError(const char *message) {
	mlibc::get_current_tcb()->rtldError = message;
}

static const char *loaderReason(LinkerError error, char (&buffer)[96]) {
	if (error == LinkerError::unsupportedMetadata) {
		const auto &metadata = initialRepository->unsupportedMetadata;
		size_t used = 0;
		auto append = [&](const char *text) {
			while (text && *text && used < sizeof(buffer) - 1)
				buffer[used++] = *text++;
		};
		append("Unsupported ELF ");
		append(metadata.feature ? metadata.feature : "metadata");
		if (metadata.numeric) {
			append(" 0x");
			for (int shift = 60; shift >= 0; shift -= 4) {
				char digit = "0123456789abcdef"[(metadata.value >> shift) & 15];
				if (used < sizeof(buffer) - 1)
					buffer[used++] = digit;
			}
		}
		buffer[used] = 0;
		return buffer;
	}

	switch (error) {
	case LinkerError::notFound: return "Cannot locate requested shared object";
	case LinkerError::outOfMemory: return "Out of memory loading shared object";
	case LinkerError::accessDenied: return "Shared object access denied";
	case LinkerError::unsupported: return "Kernel rejected image backing or ELF layout";
	case LinkerError::unresolved: return "Unresolved dependency or relocation";
	default: return "Invalid shared object image";
	}
}

static const char *formatLoaderDiagnostic(frg::string_view path, const char *reason,
		char (&buffer)[sizeof(Tcb::rtldErrorBuffer)]) {
	size_t used = 0;
	auto appendSpan = [&](const char *text, size_t count) {
		size_t room = sizeof(buffer) - 1 - used;
		if (count > room)
			count = room;
		if (count) {
			memcpy(buffer + used, text, count);
			used += count;
		}
	};
	size_t reasonBytes = strlen(reason);
	if (path.size()) {
		size_t suffixNeeded = 2 + reasonBytes;
		if (suffixNeeded + 4 < sizeof(buffer)
				&& path.size() > sizeof(buffer) - 1 - suffixNeeded) {
			size_t avail = sizeof(buffer) - 1 - suffixNeeded - 3;
			size_t head = avail / 2;
			size_t tail = avail - head;
			appendSpan(path.data(), head);
			appendSpan("...", 3);
			appendSpan(path.data() + (path.size() - tail), tail);
		} else {
			appendSpan(path.data(), path.size());
		}
		appendSpan(": ", 2);
	}
	appendSpan(reason, reasonBytes);
	buffer[used] = 0;
	return buffer;
}

static void setRtldPathError(frg::string_view path, const char *reason) {
	setRtldError(formatLoaderDiagnostic(path, reason,
			mlibc::get_current_tcb()->rtldErrorBuffer));
}

static void setRtldError(LinkerError error) {
	char reasonBuffer[96];
	const char *reason = loaderReason(error, reasonBuffer);
	frg::string_view path{initialRepository->failedPath,
			initialRepository->failedPathLength};
	setRtldPathError(path, reason);
}

[[noreturn]] static void startupImageError(LinkerError error) {
	char reason[96];
	pd_native_stderr("ld.so: ");
	if (initialRepository->failedPathLength) {
		pd_native_stderr(initialRepository->failedPath);
		pd_native_stderr(": ");
	}
	pd_native_stderr(loaderReason(error, reason));
	startupError("\n");
}

static SharedObject *objectForHandle(void *handle) {
	for (const auto &entry : *loaderHandles)
		if (entry.token == reinterpret_cast<uintptr_t>(handle))
			return entry.object;
	return nullptr;
}

static bool mutationAllowed() {
	if (!loaderBusy && !loaderExiting && !mlibc::get_current_tcb()->rtldWalkDepth)
		return true;
	setRtldError("Dynamic loader is busy");
	return false;
}

static void collectImages(frg::unique_lock<FutexLock> &lock) {
	if (loaderBusy || loaderExiting)
		return;
	auto &objects = initialRepository->loadedObjects;
	while (true) {
		for (auto object : objects)
			object->marked = object->noDelete || object->handles || object->pins;
		bool changed;
		do {
			changed = false;
			for (auto object : objects) {
				if (!object->marked)
					continue;
				for (const auto *edges : {&object->dependencies, &object->providers}) {
					for (auto edge : *edges) {
						if (!edge->marked) {
							edge->marked = true;
							changed = true;
						}
					}
				}
			}
		} while (changed);
		bool remove = false;
		for (auto object : objects) {
			if (!object->marked && object->committed) {
				object->closing = true;
				object->committed = false;
				++loaderSubs;
				remove = true;
			}
		}
		if (!remove)
			return;
		loaderBusy = true;
		lock.unlock();
		initialRepository->finalizeGultallClosing();
		lock.lock();
		for (size_t i = objects.size(); i > 0; --i)
			if (objects[i - 1]->closing)
				initialRepository->discardGultallObject(objects[i - 1]);
		loaderBusy = false;
	}
}

extern "C" EXPORT void __gultall_rtld_begin_process_exit() {
	frg::unique_lock lock{loaderStateLock};
	loaderExiting = true;
}

extern "C" EXPORT void *__gultall_rtld_pin_address(const void *address) {
	frg::unique_lock lock{loaderStateLock};
	auto object = initialRepository->findCaller(const_cast<void *>(address));
	if (!object)
		return nullptr;
	if (object->closing || object->pins == UINT_MAX)
		return reinterpret_cast<void *>(-1);
	++object->pins;
	return object;
}

extern "C" EXPORT void __gultall_rtld_unpin(void *pin) {
	if (!pin || pin == reinterpret_cast<void *>(-1))
		return;
	frg::unique_lock lock{loaderStateLock};
	auto object = static_cast<SharedObject *>(pin);
	__ensure(object->pins);
	--object->pins;
	collectImages(lock);
}

static bool preparePromotion(SharedObject *object,
		frg::vector<SharedObject *, MemoryAllocator> &queue) {
	if (!queue.try_reserve(initialRepository->loadedObjects.size()))
		return false;
	queue.push(object);
	for (size_t i = 0; i < queue.size(); ++i) {
		for (auto dependency : queue[i]->dependencies) {
			bool seen = false;
			for (auto known : queue)
				seen |= known == dependency;
			if (!seen)
				queue.push(dependency);
		}
	}
	size_t capacity;
	return !__builtin_add_overflow(globalScope->_objects.size(), queue.size(), &capacity)
			&& globalScope->_objects.try_reserve(capacity);
}

static void promoteImages(const frg::vector<SharedObject *, MemoryAllocator> &queue,
		uint64_t rts) {
	for (auto candidate : queue) {
		if (!candidate->globalRts) {
			candidate->globalRts = rts;
			globalScope->appendObject(candidate);
		}
	}
}
#endif

extern "C" void *interpreterMain(uintptr_t *entry_stack) {
	if(rtldConfig.debug)
		mlibc::infoLogger() << "Entering ld.so" << frg::endlog;
	entryStack = entry_stack;

	// Set up an early TCB such that we can cache our own TID.
	// The TID is needed to use futexes, so this caching saves a lot of syscalls.
	earlyTcb.selfPointer = &earlyTcb;
	earlyTcb.tid = mlibc::this_tid();
	if(mlibc::sysdep<TcbSet>(&earlyTcb))
		__ensure(!"sys_tcb_set() failed");
	mlibc::tcb_available_flag = true;

	runtimeTlsMapLock.initialize();
	runtimeTlsMap.initialize();
	libraryPaths.initialize(getAllocator());
	preloads.initialize(getAllocator());

	void *phdr_pointer = nullptr;
	size_t phdr_entry_size = 0;
	size_t phdr_count = 0;
	void *entry_pointer = nullptr;
	void *stack_entropy = nullptr;
#ifdef MLIBC_GULTALL_SHARED_RTLD
	uintptr_t executableBias = 0;
	bool haveExecutableBias = false;
#endif

	const char *execfn = "(executable)";

#ifndef MLIBC_STATIC_BUILD
	using ctor_fn = void(*)(void);

	ctor_fn *ldso_ctors = nullptr;
	size_t num_ldso_ctors = 0;

#ifdef MLIBC_GULTALL_SHARED_RTLD
	auto ldso_base = initialAux(entry_stack, AT_BASE);
	auto startup = reinterpret_cast<const GultallStartup *>(
			initialAux(entry_stack, atGultallStartup));
	if (!ldso_base || !startup || startup->size != sizeof(GultallStartup)
			|| startup->version != 1 || startup->flags || !startup->nativeStartup
			|| !startup->stackBase || !startup->stackSize)
		startupError("ld.so: invalid Gultall startup record\n");
#else
	auto ldso_base = getLdsoBase();
#endif
	if(rtldConfig.debug) {
		mlibc::infoLogger() << "ldso: Own base address is: 0x"
				<< frg::hex_fmt(ldso_base) << frg::endlog;
		mlibc::infoLogger() << "ldso: Own dynamic section is at: " << _DYNAMIC << frg::endlog;
	}

#ifdef __x86_64__
	// These entries are reserved on x86_64.
	// TODO: Use a fake PLT stub that reports an error message?
	_GLOBAL_OFFSET_TABLE_[1] = nullptr;
	_GLOBAL_OFFSET_TABLE_[2] = nullptr;
#endif

	// Validate our own dynamic section.
	// Here, we make sure that the dynamic linker does not need relocations itself.
	uintptr_t strtab_offset = 0;
	uintptr_t soname_str = 0;
	for(size_t i = 0; _DYNAMIC[i].d_tag != DT_NULL; i++) {
		auto ent = &_DYNAMIC[i];
		switch(ent->d_tag) {
		case DT_STRTAB: strtab_offset = ent->d_un.d_ptr; break;
		case DT_SONAME: soname_str = ent->d_un.d_val; break;
		case DT_INIT_ARRAY: ldso_ctors = reinterpret_cast<ctor_fn *>(ent->d_un.d_ptr + ldso_base); break;
		case DT_INIT_ARRAYSZ: num_ldso_ctors = ent->d_un.d_val / sizeof(ctor_fn); break;
		case DT_HASH:
		case DT_GNU_HASH:
		case DT_STRSZ:
		case DT_SYMTAB:
		case DT_SYMENT:
		case DT_RELA:
		case DT_RELASZ:
		case DT_RELAENT:
		case DT_RELACOUNT:
		case DT_DEBUG:
		case DT_REL:
		case DT_RELSZ:
		case DT_RELENT:
		case DT_RELCOUNT:
		case DT_RELR:
		case DT_RELRSZ:
		case DT_RELRENT:
		case DT_PLTGOT:
		case DT_BIND_NOW:
			continue;
		case DT_FLAGS: {
			if((ent->d_un.d_val & ~supportedDtFlags) == 0) {
				continue;
			}
			mlibc::panicLogger() << "rtld: unexpected DT_FLAGS value of " << frg::hex_fmt(ent->d_un.d_val) << " in program interpreter" << frg::endlog;
			break;
		}
		case DT_FLAGS_1: {
			if((ent->d_un.d_val & ~supportedDtFlags1) == 0) {
				continue;
			}
			mlibc::panicLogger() << "rtld: unexpected DT_FLAGS_1 value of " << frg::hex_fmt(ent->d_un.d_val) << " in program interpreter" << frg::endlog;
			break;
		}
		default:
			mlibc::panicLogger() << "rtld: unexpected dynamic entry " << ent->d_tag << " in program interpreter" << frg::endlog;
		}
	}
	__ensure(strtab_offset);
	__ensure(soname_str);

#endif // !defined(MLIBC_STATIC_BUILD)

	// Find the auxiliary vector by skipping args and environment.
	auto aux = entryStack;
	aux += *aux + 1; // First, we skip argc and all args.
	__ensure(!*aux);
	aux++;

	const char *env_ld_library_path = nullptr;
	const char *env_ld_preload = nullptr;

	auto match_config = [](frg::string_view v) {
		const frg::tuple<const frg::string_view, bool &> config_mapping[] = {
			{"MLIBC_RTLD_DEBUG", rtldConfig.debug},
			{"MLIBC_RTLD_DEBUG_VERBOSE", rtldConfig.debug},
			{"MLIBC_RTLD_DEBUG_VERBOSE", rtldConfig.debugVerbose}
		};

		for (auto [env, config] : config_mapping) {
			if (v == env)
				config = true;
		}
	};

	while(*aux) { // Loop through the environment.
		auto env = reinterpret_cast<char *>(*aux);
		frg::string_view view{env};
		size_t s = view.find_first('=');

		if(s == size_t(-1))
			mlibc::panicLogger() << "rtld: environment '" << env << "' is missing a '='" << frg::endlog;

		auto name = view.sub_string(0, s);
		auto value = const_cast<char *>(view.data() + s + 1);

		if(name == "LD_LIBRARY_PATH" && *value) {
			env_ld_library_path = value;
		}else if(name == "LD_PRELOAD" && *value) {
			env_ld_preload = value;
		}else if (*value && *value != '\0'){
			match_config(name);
		}

		aux++;
	}
	aux++;

	// Parse the actual vector.
	while(true) {
		auto value = aux + 1;
		if(!(*aux))
			break;

		if(rtldConfig.debug) {
			switch(*aux) {
				case AT_PHDR: mlibc::infoLogger() << "AT_PHDR: 0x" << frg::hex_fmt{*value} << frg::endlog; break;
				case AT_PHENT: mlibc::infoLogger() << "AT_PHENT: " << *value << frg::endlog; break;
				case AT_PHNUM: mlibc::infoLogger() << "AT_PHNUM: " << *value << frg::endlog; break;
				case AT_ENTRY: mlibc::infoLogger() << "AT_ENTRY: 0x" << frg::hex_fmt{*value} << frg::endlog; break;
				case AT_PAGESZ: mlibc::infoLogger() << "AT_PAGESZ: " << *value << frg::endlog; break;
				case AT_BASE: mlibc::infoLogger() << "AT_BASE: 0x" << frg::hex_fmt{*value} << frg::endlog; break;
				case AT_FLAGS: mlibc::infoLogger() << "AT_FLAGS: 0x" << frg::hex_fmt{*value} << frg::endlog; break;
				case AT_NOTELF: mlibc::infoLogger() << "AT_NOTELF: " << frg::hex_fmt{*value} << frg::endlog; break;
				case AT_UID: mlibc::infoLogger() << "AT_UID: " << *value << frg::endlog; break;
				case AT_EUID: mlibc::infoLogger() << "AT_EUID: " << *value << frg::endlog; break;
				case AT_GID: mlibc::infoLogger() << "AT_GID: " << *value << frg::endlog; break;
				case AT_EGID: mlibc::infoLogger() << "AT_EGID: " << *value << frg::endlog; break;
#ifdef AT_PLATFORM
 				case AT_PLATFORM: mlibc::infoLogger() << "AT_PLATFORM: " << reinterpret_cast<const char *>(*value) << frg::endlog; break;
#endif
#ifdef AT_HWCAP
				case AT_HWCAP: mlibc::infoLogger() << "AT_HWCAP: " << frg::hex_fmt{*value} << frg::endlog; break;
#endif
#ifdef AT_CLKTCK
				case AT_CLKTCK: mlibc::infoLogger() << "AT_CLKTCK: " << *value << frg::endlog; break;
#endif
#ifdef AT_FPUCW
				case AT_FPUCW: mlibc::infoLogger() << "AT_FPUCW: " << frg::hex_fmt{*value} << frg::endlog; break;
#endif
#ifdef AT_SECURE
 				case AT_SECURE: mlibc::infoLogger() << "AT_SECURE: " << *value << frg::endlog; break;
#endif
#ifdef AT_RANDOM
 				case AT_RANDOM: mlibc::infoLogger() << "AT_RANDOM: 0x" << frg::hex_fmt{*value} << frg::endlog; break;
#endif
#ifdef AT_EXECFN
				case AT_EXECFN: mlibc::infoLogger() << "AT_EXECFN: " << reinterpret_cast<const char *>(*value) << frg::endlog; break;
#endif
#ifdef AT_SYSINFO_EHDR
				case AT_SYSINFO_EHDR: mlibc::infoLogger() << "AT_SYSINFO_EHDR: 0x" << frg::hex_fmt{*value} << frg::endlog; break;
#endif
			}
		}

		// TODO: Whitelist auxiliary vector entries here?
		switch(*aux) {
#ifdef MLIBC_GULTALL_SHARED_RTLD
			case atGultallExecBias:
				executableBias = *value;
				haveExecutableBias = true;
				break;
#endif
			case AT_PHDR: phdr_pointer = reinterpret_cast<void *>(*value); break;
			case AT_PHENT: phdr_entry_size = *value; break;
			case AT_PHNUM: phdr_count = *value; break;
			case AT_ENTRY: entry_pointer = reinterpret_cast<void *>(*value); break;
			case AT_EXECFN: execfn = reinterpret_cast<const char *>(*value); break;
			case AT_RANDOM: stack_entropy = reinterpret_cast<void*>(*value); break;
			case AT_SECURE: rtldConfig.secureRequired = reinterpret_cast<uintptr_t>(*value); break;
#ifdef AT_SYSINFO_EHDR
			case AT_SYSINFO_EHDR: vdsoBase = reinterpret_cast<uintptr_t>(*value); break;
#endif
		}

		aux += 2;
	}

#ifndef MLIBC_STATIC_BUILD
	globalDebugInterface.base = reinterpret_cast<void*>(ldso_base);

#ifdef MLIBC_GULTALL_SHARED_RTLD
	(void)env_ld_library_path;
	(void)env_ld_preload;
	for (frg::string_view directory : {"/lib", "/usr/lib", "/usr/local/lib", "/opt/lib"})
		libraryPaths->push_back(directory);
#else
	// Handle the LD_LIBRARY_PATH and LD_PRELOAD environment variables.
	// This is done here as it needs to know if rtldConfig.secureRequired is set.
	if (rtldConfig.secureRequired) {
		if (rtldConfig.debug)
			mlibc::infoLogger() << "rtld: running in secure mode" << frg::endlog;
	} else {
		if (env_ld_library_path) {
			for(auto path : parseList(env_ld_library_path, ":;"))
				libraryPaths->push_back(path);
		}

		if (env_ld_preload)
			*preloads = parseList(env_ld_preload, " :");
	}

	for (const frg::string_view path : parseList(MLIBC_DEFAULT_LIBRARY_PATHS, "\n")) {
		libraryPaths->push_back(path);
	}
#endif

// This is here because libgcc will add a global constructor on glibc Linux
// (which is what it believes we are due to the aarch64-linux-gnu toolchain)
// in order to check if LSE atomics are supported.
//
// This is not necessary on a custom Linux toolchain and is purely an artifact of
// using the host toolchain.
#if defined(__aarch64__) && defined(__gnu_linux__)
	for (size_t i = 0; i < num_ldso_ctors; i++) {
		if(rtldConfig.debug)
			mlibc::infoLogger() << "ldso: Running own constructor at "
					<< reinterpret_cast<void *>(ldso_ctors[i])
					<< frg::endlog;
		ldso_ctors[i]();
	}
#else
	if (num_ldso_ctors > 0) {
		mlibc::panicLogger() << "ldso: Found unexpected own global constructor(s), init_array starts at: "
				<< ldso_ctors
				<< frg::endlog;
	}
#endif

#else
	(void)env_ld_library_path;
	(void)env_ld_preload;
	auto ehdr = reinterpret_cast<elf_ehdr*>(__ehdr_start);
	phdr_pointer = reinterpret_cast<void*>((uintptr_t)ehdr->e_phoff + (uintptr_t)ehdr);
	phdr_entry_size = ehdr->e_phentsize;
	phdr_count = ehdr->e_phnum;
	entry_pointer = reinterpret_cast<void*>(ehdr->e_entry);
#endif
	__ensure(phdr_pointer);
	__ensure(entry_pointer);

	if(rtldConfig.debug)
		mlibc::infoLogger() << "ldso: Executable PHDRs are at " << phdr_pointer
				<< frg::endlog;

	// perform the initial dynamic linking
	initialRepository.initialize();

	globalScope.initialize(true);

	if (vdsoBase)
		setupVdso(vdsoBase);

	// Add the dynamic linker, as well as the exectuable to the repository.
	// We inject the executable first such that it is the first entry in dl_iterate_phdr.
#if defined(MLIBC_GULTALL_SHARED_RTLD)
	loaderHandles.initialize(getAllocator());
	if (!haveExecutableBias && phdr_entry_size == sizeof(elf_phdr)) {
		auto headers = static_cast<const elf_phdr *>(phdr_pointer);
		for (size_t i = 0; i < phdr_count; ++i) {
			if (headers[i].p_type == PT_PHDR) {
				executableBias = reinterpret_cast<uintptr_t>(phdr_pointer) - headers[i].p_vaddr;
				haveExecutableBias = true;
				break;
			}
		}
	}
	if (!haveExecutableBias)
		startupError("ld.so: missing executable load bias\n");
	auto executable = initialRepository->injectGultallImage(execfn, execfn, executableBias,
			phdr_pointer, phdr_count, phdr_entry_size, entry_pointer, true,
			startup->mainFilesystem, startup->mainInode);
	if (!executable)
		startupImageError(executable.error());
	executableSO = executable.value();
#elif !defined(MLIBC_STATIC_BUILD)
	executableSO = initialRepository->injectObjectFromPhdrs(execfn,
		frg::string<MemoryAllocator> { execfn, getAllocator() },
		phdr_pointer, phdr_entry_size, phdr_count, entry_pointer, 1);
#else
	executableSO = initialRepository->injectStaticObject(execfn,
			frg::string<MemoryAllocator>{ execfn, getAllocator() },
			phdr_pointer, phdr_entry_size, phdr_count, entry_pointer, 1);
	globalDebugInterface.base = (void*)executableSO->baseAddress;
#endif

#ifndef MLIBC_STATIC_BUILD
	auto ldso_soname = reinterpret_cast<const char *>(ldso_base + strtab_offset + soname_str);
	auto ldso_ehdr = reinterpret_cast<elf_ehdr *>(__ehdr_start);
	auto ldso_phdr = reinterpret_cast<elf_phdr *>(ldso_base + ldso_ehdr->e_phoff);
#ifdef MLIBC_GULTALL_SHARED_RTLD
	auto interpreter = initialRepository->injectGultallImage(ldso_soname, "/lib/ld.so",
			ldso_base, ldso_phdr, ldso_ehdr->e_phnum, ldso_ehdr->e_phentsize, nullptr,
			false, startup->interpreterFilesystem, startup->interpreterInode);
	if (!interpreter)
		startupImageError(interpreter.error());
	if (frg::string_view{ldso_soname} != "ld.so")
		startupError("ld.so: invalid interpreter dynamic metadata\n");
	initialRepository->bootstrapInterpreter = interpreter.value();
	interpreter.value()->wasLinked = true;
#else
	auto ldso = initialRepository->injectObjectFromDts(ldso_soname,
		frg::string<MemoryAllocator> { getAllocator() },
		ldso_base, _DYNAMIC, 1);
	ldso->phdrPointer = ldso_phdr;
	ldso->phdrCount = ldso_ehdr->e_phnum;
	ldso->phdrEntrySize = ldso_ehdr->e_phentsize;
	ldso->path = executableSO->interpreterPath;
#endif

	// Discover dependencies in a breadth-first search.
	for (size_t i = 0; i < initialRepository->dependencyQueue.size(); i++) {
		auto current = initialRepository->dependencyQueue[i];
#ifdef MLIBC_GULTALL_SHARED_RTLD
		initialRepository->clearDiagnostic();
#endif
		auto result = initialRepository->discoverDependenciesFromLoadedObject(current);
#ifdef MLIBC_GULTALL_SHARED_RTLD
		if (!result)
			startupImageError(result.error());
#else
		__ensure(result);
#endif
		current->dependenciesDiscovered = true;
	}
#endif

	globalDebugInterface.head = &executableSO->linkMap;
	executableSO->inLinkMap = true;
	Loader linker{globalScope.get(), executableSO, true, 1};
#ifdef MLIBC_GULTALL_SHARED_RTLD
	if (!initialRepository->reserveDestructQueue(initialRepository->loadedObjects.size())
			|| !linker.linkObjects(executableSO))
		startupError("ld.so: could not relocate startup images\n");
#else
	__ensure(linker.linkObjects(executableSO));
#endif

	mlibc::initStackGuard(stack_entropy);

	auto tcb = allocateTcb();
	if(!tcb)
		mlibc::sysdep<Exit>(127);
	tcb->tid = earlyTcb.tid;
	if(mlibc::sysdep<TcbSet>(tcb))
		__ensure(!"sys_tcb_set() failed");
#ifdef MLIBC_GULTALL_SHARED_RTLD
	tcb->stackAddr = reinterpret_cast<void *>(startup->stackBase);
	tcb->stackSize = startup->stackSize;
	tcb->guardSize = 4096;
	initTlsObjects(tcb, initialRepository->loadedObjects, true);
	for (auto object : initialRepository->loadedObjects) {
		if (object->relroSize
				&& pd_native_mprotect(object->relroBase, object->relroSize, 1, 1))
			startupError("ld.so: could not seal image RELRO\n");
		if (object->soName && frg::string_view{object->soName} == "libc.so") {
			if (hostedLibc)
				startupError("ld.so: multiple shared libc providers\n");
			hostedLibc = object;
		}
		object->committed = true;
		object->noDelete = true;
		++loaderAdds;
	}
	if (hostedLibc) {
		auto hook = resolveInObject(hostedLibc, "__gultall_libc_bootstrap_v1", frg::null_opt);
		if (!hook || ELF_ST_TYPE(hook->symbol()->st_info) != STT_FUNC
				|| reinterpret_cast<int (*)(uintptr_t *, uintptr_t)>(hook->virtualAddress())(
						entry_stack, tcb->stackCanary))
			startupError("ld.so: shared libc bootstrap failed\n");
		auto diagnostic = resolveInObject(hostedLibc, "__gultall_libc_diagnostic", frg::null_opt);
		if (diagnostic && ELF_ST_TYPE(diagnostic->symbol()->st_info) == STT_FUNC)
			__gultall_rtld_set_diagnostic(
					reinterpret_cast<void (*)(const char *)>(diagnostic->virtualAddress()));
	}
#else
	if constexpr (mlibc::IsImplemented<HostedStartup>) {
		if (mlibc::sysdep_or_panic<HostedStartup>())
			mlibc::sysdep_or_panic<Exit>(127);
	}
#endif

	globalDebugInterface.ver = 1;
	globalDebugInterface.brk = &dl_debug_state;
	globalDebugInterface.state = 0;
	dl_debug_state();

#ifdef MLIBC_GULTALL_SHARED_RTLD
	loaderBusy = true;
#endif
	linker.initObjects(initialRepository.get());
#ifdef MLIBC_GULTALL_SHARED_RTLD
	loaderBusy = false;
	initialRepository->dependencyQueue.clear();
#endif

	if(rtldConfig.debug)
		mlibc::infoLogger() << "Leaving ld.so, jump to "
				<< (void *)executableSO->entry << frg::endlog;
	return executableSO->entry;
}

const char *lastError;

extern "C" [[ gnu::visibility("default") ]] uintptr_t *__dlapi_entrystack() {
	return entryStack;
}

extern "C" [[ gnu::visibility("default") ]]
const char *__dlapi_error() {
#ifdef MLIBC_GULTALL_SHARED_RTLD
	auto &error = mlibc::get_current_tcb()->rtldError;
	auto result = error;
	error = nullptr;
	return result;
#else
	auto error = lastError;
	lastError = nullptr;
	return error;
#endif
}

extern "C" [[ gnu::visibility("default") ]]
void *__dlapi_get_tls(struct __abi_tls_entry *entry) {
#ifdef MLIBC_GULTALL_SHARED_RTLD
	auto address = gultallTlsAddress(entry->module);
	if (!address)
		return nullptr;
	return static_cast<char *>(address) + entry->offset;
#elif defined(MLIBC_GULTALL)
	return reinterpret_cast<char *>(accessDtv(reinterpret_cast<SharedObject *>(entry->module)))
			+ entry->offset;
#else
	return reinterpret_cast<char *>(accessDtv(entry->object)) + entry->offset;
#endif
}

extern "C" [[ gnu::visibility("default") ]]
const mlibc::RtldConfig &__dlapi_get_config() {
	return rtldConfig;
}

extern "C" [[ gnu::visibility("default") ]] void __dlapi_exit() {
#ifdef MLIBC_GULTALL_SHARED_RTLD
	__gultall_rtld_begin_process_exit();
#endif
	initialRepository->destructObjects();
}

#if __MLIBC_POSIX_OPTION

extern "C" [[ gnu::visibility("default") ]]
void *__dlapi_open(const char *file, int flags, void *returnAddress) {
#ifdef MLIBC_GULTALL_SHARED_RTLD
	(void)returnAddress;
	frg::unique_lock lock{loaderStateLock};
	if (!mutationAllowed())
		return nullptr;
	if ((flags & ~(RTLD_NOW | RTLD_LAZY | RTLD_GLOBAL | RTLD_NODELETE))
			|| (flags & (RTLD_NOW | RTLD_LAZY)) == (RTLD_NOW | RTLD_LAZY)) {
		setRtldError("Unsupported dlopen flags");
		return nullptr;
	}
	if (nextHandle == UINTPTR_MAX || rtsCounter == UINT64_MAX
			|| !loaderHandles->try_reserve(loaderHandles->size() + 1)) {
		setRtldError("Cannot allocate a dynamic loader handle");
		return nullptr;
	}
	auto rts = rtsCounter++;
	initialRepository->clearDiagnostic();
	auto &objects = initialRepository->loadedObjects;
	auto first = objects.size();
	frg::scope_exit rollback{[&] {
		initialRepository->dependencyQueue.clear();
		while (objects.size() > first)
			initialRepository->discardGultallObject(objects.back());
	}};

	auto object = executableSO;
	if (file) {
		frg::string_view name{file};
		auto admitted = name.find_first('/') == size_t(-1)
				? initialRepository->requestObjectWithName(name, nullptr, nullptr, true, rts)
				: initialRepository->requestObjectAtPath(name, nullptr, true, rts);
		if (!admitted) {
			setRtldError(admitted.error());
			return nullptr;
		}
		object = admitted.value();
	}
	frg::vector<SharedObject *, MemoryAllocator> promotion{getAllocator()};
	auto initialize = [&] {
		for (size_t i = first; i < objects.size(); ++i) {
			auto candidate = objects[i];
			if (candidate->soName && frg::string_view{candidate->soName} == "libc.so") {
				setRtldPathError(candidate->path,
						"Shared libc can only be admitted at process startup");
				return false;
			}
			auto discovered = initialRepository->discoverDependenciesFromLoadedObject(candidate);
			if (!discovered) {
				setRtldError(discovered.error());
				return false;
			}
			candidate->dependenciesDiscovered = true;
		}
		if ((flags & RTLD_GLOBAL) && !preparePromotion(object, promotion)) {
			setRtldError("Could not promote shared object dependencies");
			return false;
		}
		if (first == objects.size())
			return true;
		if (loaderAdds > UINT64_MAX - (objects.size() - first)) {
			setRtldError("Dynamic loader publication counter exhausted");
			return false;
		}
		Loader linker{object->localScope, nullptr, false, rts};
		if (!initialRepository->reserveDestructQueue(objects.size() - first)
				|| !linker.linkObjects(object)) {
			setRtldError("Could not relocate shared object, seal RELRO, or prepare TLS");
			return false;
		}

		loaderBusy = true;
		lock.unlock();
		linker.initObjects(initialRepository.get());
		lock.lock();
		loaderBusy = false;
		for (size_t i = first; i < objects.size(); ++i) {
			objects[i]->committed = true;
			++loaderAdds;
		}
		return true;
	};
	if (!initialize())
		return nullptr;
	promoteImages(promotion, rts);
	if (flags & RTLD_NODELETE)
		object->noDelete = true;
	auto token = nextHandle++;
	loaderHandles->push({token, object});
	++object->handles;
	initialRepository->dependencyQueue.clear();
	rollback.release();
	collectImages(lock);
	return reinterpret_cast<void *>(token);
#else
	if (rtldConfig.debug)
		mlibc::infoLogger() << "rtld: __dlapi_open(" << (file ? file : "nullptr") << ")" << frg::endlog;

	if (flags & RTLD_DEEPBIND)
		mlibc::infoLogger() << "rtld: dlopen(RTLD_DEEPBIND) is unsupported" << frg::endlog;

	if(!file)
		return executableSO;
	if constexpr (mlibc::IsImplemented<ThreadCreateNative>)
		return nullptr; // Gultall managed threads use a fixed static TLS layout.

	// TODO: Thread-safety!
	auto rts = rtsCounter++;

	auto objectName = frg::string_view{file};
	auto lastSlash = objectName.find_last('/');
	if (lastSlash != static_cast<size_t>(-1))
		objectName = objectName.sub_string(lastSlash + 1, objectName.size() - (lastSlash + 1));

	SharedObject *object = initialRepository->findLoadedObject(objectName);
	if (object && object->globalRts == 0 && (flags & RTLD_GLOBAL)) {
		// The object was opened with RTLD_LOCAL, but we are called with RTLD_GLOBAL.
		// According to the man page, we should promote to the global scope here.
		object->globalRts = rts;
		globalScope->appendObject(object);
	} else if ((flags & RTLD_NOLOAD) == 0) {
		bool isGlobal = flags & RTLD_GLOBAL;
		Scope *newScope = isGlobal ? globalScope.get() : nullptr;

		frg::expected<LinkerError, SharedObject *> objectResult;
		if (frg::string_view{file}.find_first('/') == size_t(-1)) {
			// In order to know which RUNPATH / RPATH to process, we must find the calling object.
			SharedObject *origin = initialRepository->findCaller(returnAddress);
			if (!origin) {
				// When we can't find the origin, assume it's the main executable (copies glibc behavior)
				origin = executableSO;
			}

			objectResult = initialRepository->requestObjectWithName(file, origin, newScope, !isGlobal, rts);
		} else {
			objectResult = initialRepository->requestObjectAtPath(file, newScope, !isGlobal, rts);
		}

		if(!objectResult) {
			switch (objectResult.error()) {
			case LinkerError::success:
				__builtin_unreachable();
			case LinkerError::notFound:
				lastError = "Cannot locate requested DSO";
				break;
			case LinkerError::fileTooShort:
				lastError = "File too short";
				break;
			case LinkerError::notElf:
				lastError = "File is not an ELF file";
				break;
			case LinkerError::wrongElfType:
				lastError = "File has wrong ELF type";
				break;
			case LinkerError::outOfMemory:
				lastError = "Out of memory";
				break;
			case LinkerError::invalidProgramHeader:
				lastError = "File has invalid program header";
				break;
			case LinkerError::unsupportedMetadata:
			case LinkerError::unsupported:
				lastError = "Unsupported shared object feature";
				break;
			case LinkerError::accessDenied:
				lastError = "Shared object access denied";
				break;
			case LinkerError::unresolved:
				lastError = "Unresolved shared object dependency";
				break;
			}
			return nullptr;
		}

		object = objectResult.value();
		if (!initialRepository->discoverDependenciesFromLoadedObject(object))
			return nullptr;
		for (size_t i = 0; i < initialRepository->dependencyQueue.size(); i++) {
			auto current = initialRepository->dependencyQueue[i];
			if(!current->dependenciesDiscovered) {
				if (!initialRepository->discoverDependenciesFromLoadedObject(current))
					return nullptr;
				current->dependenciesDiscovered = true;
			}
		}

		Loader linker{object->localScope, nullptr, false, rts};
		linker.linkObjects(object);
		linker.initObjects(initialRepository.get());
	}

	dl_debug_state();

	return object;
#endif
}

extern "C" [[ gnu::visibility("default") ]]
void *__dlapi_resolve(void *handle, const char *string, void *returnAddress, const char *version) {
#ifdef MLIBC_GULTALL_SHARED_RTLD
	(void)returnAddress;
	frg::unique_lock lock{loaderStateLock};
	if (version || handle == RTLD_NEXT) {
		setRtldError("Unsupported dynamic symbol lookup mode");
		return nullptr;
	}
	if (!string) {
		setRtldError("Null dynamic symbol name");
		return nullptr;
	}
	frg::optional<ObjectSymbol> symbol;
	auto root = handle ? objectForHandle(handle) : nullptr;
	if (handle && !root) {
		setRtldError("Invalid dynamic loader handle");
		return nullptr;
	}
	if (!root || root == executableSO) {
		symbol = globalScope->resolveSymbol(string, 0, 0, frg::null_opt);
	} else {
		frg::vector<SharedObject *, MemoryAllocator> queue{getAllocator()};
		if (!queue.try_reserve(initialRepository->loadedObjects.size())) {
			setRtldError("Out of memory resolving dynamic symbol");
			return nullptr;
		}
		queue.push(root);
		for (size_t i = 0; i < queue.size(); ++i) {
			auto object = queue[i];
			symbol = resolveInObject(object, string, frg::null_opt);
			if (symbol)
				break;
			for (auto dependency : object->dependencies) {
				bool seen = false;
				for (auto visited : queue)
					seen |= visited == dependency;
				if (!seen)
					queue.push(dependency);
			}
		}
	}
	if (!symbol) {
		setRtldError("Cannot resolve requested symbol");
		return nullptr;
	}
	if (ELF_ST_TYPE(symbol->symbol()->st_info) == STT_TLS) {
		auto address = gultallTlsAddress(symbol->object()->tlsId());
		if (!address || symbol->symbol()->st_value >= symbol->object()->tlsSegmentSize) {
			setRtldError("Unavailable dynamic TLS symbol");
			return nullptr;
		}
		return static_cast<char *>(address) + symbol->symbol()->st_value;
	}
	return reinterpret_cast<void *>(symbol->virtualAddress());
#else
	if (rtldConfig.debug) {
		const char *name;
		bool quote = false;
		if (handle == RTLD_DEFAULT) {
			name = "RTLD_DEFAULT";
		} else if (handle == RTLD_NEXT) {
			name = "RTLD_NEXT";
		} else {
			name = ((SharedObject *)handle)->name.data();
			quote = true;
		}

		mlibc::infoLogger() << "rtld: __dlapi_resolve(" << (quote ? "\"" : "") << name
			<< (quote ? "\"" : "") << ", \"" << string << "\")" << frg::endlog;
	}

	frg::optional<ObjectSymbol> target;
	frg::optional<SymbolVersion> targetVersion = frg::null_opt;

	if(version)
		targetVersion = SymbolVersion{version};

	if (handle == RTLD_DEFAULT) {
		SharedObject *origin = initialRepository->findCaller(returnAddress);
		if (!origin)
			mlibc::panicLogger() << "rtld: unable to determine calling object of dlsym "
				<< "(ra = " << returnAddress << ")" << frg::endlog;

		if (origin->symbolicResolution)
			target = resolveInObject(origin, string, targetVersion);

		if (!target)
			target = globalScope->resolveSymbol(string, 0, 0, targetVersion);
	} else if (handle == RTLD_NEXT) {
		SharedObject *origin = initialRepository->findCaller(returnAddress);
		if (!origin) {
			mlibc::panicLogger() << "rtld: unable to determine calling object of dlsym "
				<< "(ra = " << returnAddress << ")" << frg::endlog;
		}

		target = Scope::resolveGlobalOrLocalNext(*globalScope, origin->localScope, string, origin, targetVersion);
	} else {
		// POSIX does not unambiguously state how dlsym() is supposed to work; it just
		// states that "The symbol resolution algorithm used shall be dependency order
		// as described in dlopen()".
		//
		// Linux libc's lookup the symbol in the given DSO and all of its dependencies
		// in breadth-first order. That is also what we implement here.
		//
		// Note that this *differs* from the algorithm that is used for relocations
		// (since the algorithm used for relocations takes (i) the global scope,
		// and (ii) the local scope of the DSO into account (which can contain more objects
		// than just the dependencies of the DSO, if the DSO was loaded as a dependency
		// of a dlopen()ed DSO).

		frg::vector<SharedObject *, MemoryAllocator> queue{getAllocator()};

		struct Token { };
		frg::hash_map<
				SharedObject *, Token,
				frg::hash<SharedObject *>, MemoryAllocator
		> visited{frg::hash<SharedObject *>{}, getAllocator()};

		auto root = reinterpret_cast<SharedObject *>(handle);
		visited.insert(root, Token{});
		queue.push_back(root);

		for(size_t i = 0; i < queue.size(); i++) {
			auto current = queue[i];

			target = resolveInObject(current, string, targetVersion);
			if(target)
				break;

			for(auto dep : current->dependencies) {
				if(visited.get(dep))
					continue;
				visited.insert(dep, Token{});
				queue.push_back(dep);
			}
		}
	}

	if (!target) {
		if (rtldConfig.debug)
			mlibc::infoLogger() << "rtld: could not resolve \"" << string << "\"" << frg::endlog;

		lastError = "Cannot resolve requested symbol";
		return nullptr;
	}
	return reinterpret_cast<void *>(target->virtualAddress());
#endif
}

extern "C" [[gnu::visibility("default")]]
void *__dlapi_vdsosym(const char *string, const char *version) {
	if (!string)
		return nullptr;

	if (!vdsoBase)
		return nullptr;

	if (rtldConfig.debug)
		mlibc::infoLogger() << "rtld: __dlapi_vdsosym(\"" << string << "\", "
		                    << (version ? "\"" : "") << (version ? version : "nullptr")
		                    << (version ? "\"" : "") << ")" << frg::endlog;

	auto ehdr = reinterpret_cast<elf_ehdr *>(vdsoBase);
	elf_dyn *dynamic = nullptr;
	uintptr_t actual_base = 0;

	for (size_t i = 0; i < ehdr->e_phnum; i++) {
		auto phdr = reinterpret_cast<elf_phdr *>(vdsoBase + ehdr->e_phoff + i * ehdr->e_phentsize);
		// On x86_64 Linux, this appears to be equal to the vDSO base, but on other platforms like
		// aarch64 it is 0, and the actual address is already relocated.
		if (phdr->p_type == PT_LOAD)
			actual_base = vdsoBase - phdr->p_vaddr + phdr->p_offset;
		if (phdr->p_type == PT_DYNAMIC)
			dynamic = reinterpret_cast<elf_dyn *>(vdsoBase + phdr->p_offset);
	}

	size_t symtab_size = 0;
	elf_sym* symtab = nullptr;
	const char* strtab = nullptr;

	while (dynamic->d_tag != DT_NULL) {
		switch (dynamic->d_tag) {
			case DT_SYMTAB:
				symtab = reinterpret_cast<elf_sym*>(actual_base + dynamic->d_un.d_ptr);
				break;
			case DT_STRTAB:
				strtab = reinterpret_cast<const char*>(actual_base + dynamic->d_un.d_ptr);
				break;
			case DT_HASH:
				symtab_size = reinterpret_cast<SystemVHashTableHeader*>(actual_base + dynamic->d_un.d_ptr)->nChain;
				break;
		}
		dynamic++;
	}

	if (!symtab_size || !symtab || !strtab)
		return nullptr;

	for (size_t i = 0; i < symtab_size; i++) {
		// Check if this symbol has one of the accepted types and binds.
		if (!(1 << ELF_ST_TYPE(symtab[i].st_info) & (1 << STT_NOTYPE | 1 << STT_OBJECT | 1 << STT_FUNC)))
			continue;

		if (!(1 << ELF_ST_BIND(symtab[i].st_info) & (1 << STB_GLOBAL | 1 << STB_WEAK | 1 << STB_GNU_UNIQUE)))
			continue;

		if (frg::string_view {string} != frg::string_view {&strtab[symtab[i].st_name]})
			continue;

		// TODO: Symbol versioning

		uintptr_t addr = actual_base + symtab[i].st_value;
		if (ELF_ST_TYPE(symtab[i].st_info) == STT_GNU_IFUNC)
			addr = reinterpret_cast<uintptr_t (*)()>(addr)();
		return reinterpret_cast<void *>(addr);
	}

	return nullptr;
}

extern "C" [[ gnu::visibility("default") ]]
int __dlapi_reverse(const void *ptr, __dlapi_symbol *info) {
#ifdef MLIBC_GULTALL_SHARED_RTLD
	frg::unique_lock lock{loaderStateLock};
	auto object = initialRepository->findCaller(const_cast<void *>(ptr));
	if (!object || !object->committed || object->closing)
		return -1;

	const char *file = object->path.data();
	const char *name = nullptr;
	void *address = nullptr;
	for (size_t i = 0; i < object->symbolCount; ++i) {
		auto [symbol, version] = object->getSymbolByIndex(i);
		(void)version;
		auto entry = symbol.symbol();
		if (entry->st_shndx == SHN_UNDEF || entry->st_shndx == SHN_ABS
				|| ELF_ST_TYPE(entry->st_info) == STT_TLS || !entry->st_name)
			continue;
		if (ELF_ST_BIND(entry->st_info) != STB_GLOBAL && ELF_ST_BIND(entry->st_info) != STB_WEAK)
			continue;
		auto target = reinterpret_cast<uintptr_t>(ptr);
		auto value = symbol.virtualAddress();
		if (target == value || (target > value && target - value < entry->st_size)) {
			name = symbol.getString();
			address = reinterpret_cast<void *>(value);
			break;
		}
	}

	size_t fileBytes = strlen(file) + 1;
	size_t nameBytes = name ? strlen(name) + 1 : 0;
	size_t bytes;
	if (__builtin_add_overflow(fileBytes, nameBytes, &bytes))
		return -1;
	auto names = static_cast<char *>(getAllocator().allocate(bytes));
	if (!names)
		return -1;
	memcpy(names, file, fileBytes);
	if (name)
		memcpy(names + fileBytes, name, nameBytes);
	auto tcb = mlibc::get_current_tcb();
	if (tcb->rtldDladdrNames)
		getAllocator().free(tcb->rtldDladdrNames);
	tcb->rtldDladdrNames = names;
	*info = {names, reinterpret_cast<void *>(object->baseAddress),
			name ? names + fileBytes : nullptr, address, nullptr, nullptr};
	return 0;
#else
	if (rtldConfig.debug)
		mlibc::infoLogger() << "rtld: __dlapi_reverse(" << ptr << ")" << frg::endlog;

	for(size_t i = 0; i < initialRepository->loadedObjects.size(); i++) {
		auto object = initialRepository->loadedObjects[i];

		auto eligible = [&] (ObjectSymbol cand) {
			if(cand.symbol()->st_shndx == SHN_UNDEF)
				return false;

			auto bind = ELF_ST_BIND(cand.symbol()->st_info);
			if(bind != STB_GLOBAL && bind != STB_WEAK)
				return false;

			return true;
		};

		size_t start_symbols =  0;
		size_t num_symbols =  0;

		if(object->hashStyle == HashStyle::systemV) {
			auto hash_table = (Elf64_Word *)(object->baseAddress + object->hashTableOffset);

			// nchain == number of symtab entries
			num_symbols = hash_table[1];
		} else if(object->hashStyle == HashStyle::gnu) {
			size_t last_sym = 0;

			auto hash_table = reinterpret_cast<GnuHashTableHeader *>(object->baseAddress + object->hashTableOffset);
			auto bucket = reinterpret_cast<uint32_t *>(uintptr_t(hash_table) + sizeof(*hash_table) + (hash_table->bloomSize * sizeof(elf_addr)));
			auto chains = reinterpret_cast<uint32_t *>(uintptr_t(bucket) + hash_table->nBuckets * 4);

			if (hash_table->nBuckets) {
				for(size_t i = 0; i < hash_table->nBuckets; i++) {
				if(last_sym < bucket[i])
					last_sym = bucket[i];
				}

				while(!(chains[last_sym - hash_table->symbolOffset] & 1))
					last_sym++;
			}

			start_symbols = hash_table->symbolOffset;
			num_symbols = last_sym;
		} else {
			__ensure(!"unexpected hash style!");
		}

		for(size_t i = start_symbols; i < num_symbols; i++) {
			ObjectSymbol cand{object, (elf_sym *)(object->baseAddress
					+ object->symbolTableOffset + i * sizeof(elf_sym))};
			if(eligible(cand) && cand.contains(reinterpret_cast<uintptr_t>(ptr))) {
				if (rtldConfig.debug)
					mlibc::infoLogger() << "rtld: Found symbol " << cand.getString() << " in object "
							<< object->path << frg::endlog;

				info->file = object->path.data();
				info->base = reinterpret_cast<void *>(object->baseAddress);
				info->symbol = cand.getString();
				info->address = reinterpret_cast<void *>(cand.virtualAddress());
				info->elf_symbol = cand.symbol();
				info->link_map = &object->linkMap;
				return 0;
			}
		}
	}

	// Not found, find the DSO it should be in.
	for(size_t i = 0; i < initialRepository->loadedObjects.size(); i++) {
		auto object = initialRepository->loadedObjects[i];

		for(size_t j = 0; j < object->phdrCount; j++) {
			auto phdr = (elf_phdr *)((uintptr_t)object->phdrPointer + j * object->phdrEntrySize);
			if(phdr->p_type != PT_LOAD) {
				continue;
			}
			uintptr_t start = object->baseAddress + phdr->p_vaddr;
			uintptr_t end = start + phdr->p_memsz;
			if(reinterpret_cast<uintptr_t>(ptr) >= start && reinterpret_cast<uintptr_t>(ptr) < end) {
				if (rtldConfig.debug)
					mlibc::infoLogger() << "rtld: Found DSO " << object->path << frg::endlog;
				info->file = object->path.data();
				info->base = reinterpret_cast<void *>(object->baseAddress);
				info->symbol = nullptr;
				info->address = nullptr;
				info->elf_symbol = nullptr;
				info->link_map = &object->linkMap;
				return 0;
			}
		}
	}

	if (rtldConfig.debug)
		mlibc::infoLogger() << "rtld: Could not find symbol in __dlapi_reverse()" << frg::endlog;

	return -1;
#endif
}

extern "C" [[ gnu::visibility("default") ]]
int __dlapi_close([[maybe_unused]] void *handle) {
#ifdef MLIBC_GULTALL_SHARED_RTLD
	frg::unique_lock lock{loaderStateLock};
	if (!mutationAllowed())
		return -1;
	auto &handles = *loaderHandles;
	for (size_t i = 0; i < handles.size(); ++i) {
		if (handles[i].token == reinterpret_cast<uintptr_t>(handle)) {
			auto object = handles[i].object;
			handles[i] = handles.back();
			handles.pop();
			__ensure(object->handles);
			--object->handles;
			collectImages(lock);
			return 0;
		}
	}
	setRtldError("Invalid dynamic loader handle");
	return -1;
#else
	if (rtldConfig.debug)
		mlibc::infoLogger() << "mlibc: dlclose() is a no-op" << frg::endlog;
	return 0;
#endif
}

#endif

#ifdef MLIBC_GULTALL_SHARED_RTLD
extern "C" EXPORT
int __dlapi_iterate_phdr(int (*callback)(struct dl_phdr_info *, size_t, void*), void *data, int *error) {
	struct Entry {
		SharedObject *object;
		dl_phdr_info info;
	};
	frg::vector<Entry, MemoryAllocator> snapshot{getAllocator()};
	frg::unique_lock lock{loaderStateLock};
	if (!snapshot.try_reserve(initialRepository->loadedObjects.size())) {
		*error = ENOMEM;
		return -1;
	}
	for (auto object : initialRepository->loadedObjects) {
		if (!object->committed || object->closing)
			continue;
		if (object->pins == UINT_MAX) {
			for (auto &entry : snapshot)
				--entry.object->pins;
			*error = EOVERFLOW;
			return -1;
		}
		++object->pins;
		dl_phdr_info info{};
		info.dlpi_addr = object->baseAddress;
		info.dlpi_name = object->isMainObject ? "" : object->path.data();
		info.dlpi_phdr = static_cast<const ElfW(Phdr) *>(object->phdrPointer);
		info.dlpi_phnum = object->phdrCount;
		info.dlpi_adds = loaderAdds;
		info.dlpi_subs = loaderSubs;
		if (object->tlsModel != TlsModel::null) {
			info.dlpi_tls_modid = object->tlsId();
			info.dlpi_tls_data = tryAccessDtv(object);
		}
		snapshot.push(Entry{object, info});
	}
	auto tcb = mlibc::get_current_tcb();
	++tcb->rtldWalkDepth;
	lock.unlock();
	int result = 0;
	for (auto &entry : snapshot) {
		result = callback(&entry.info, sizeof(entry.info), data);
		if (result)
			break;
	}
	lock.lock();
	--tcb->rtldWalkDepth;
	for (auto &entry : snapshot)
		--entry.object->pins;
	collectImages(lock);
	return result;
}
#else
extern "C" EXPORT
int __dlapi_iterate_phdr(int (*callback)(struct dl_phdr_info *, size_t, void*), void *data) {
	int last_return = 0;
	for (auto object : initialRepository->loadedObjects) {
		struct dl_phdr_info info;
		info.dlpi_addr = object->baseAddress;

		if(object->isMainObject) {
			info.dlpi_name = "";
		} else if(!object->path.empty()) {
			info.dlpi_name = object->path.data();
		} else {
			info.dlpi_name = object->name.data();
		}
		info.dlpi_phdr = static_cast<ElfW(Phdr)*>(object->phdrPointer);
		info.dlpi_phnum = object->phdrCount;
		info.dlpi_adds = rtsCounter;
		info.dlpi_subs = 0; // TODO(geert): implement dlclose().
		if (object->tlsModel != TlsModel::null)
			info.dlpi_tls_modid = object->tlsIndex;
		else
			info.dlpi_tls_modid = 0;
		info.dlpi_tls_data = tryAccessDtv(object);

		last_return = callback(&info, sizeof(struct dl_phdr_info), data);
		if(last_return)
			return last_return;
	}

	return last_return;
}
#endif

extern "C" [[ gnu::visibility("default") ]]
void __dlapi_enter(uintptr_t *entry_stack) {
#if MLIBC_STATIC_BUILD
	interpreterMain(entry_stack);
#else
	(void)entry_stack;
#endif
}

#if __MLIBC_GLIBC_OPTION

extern "C" [[gnu::visibility("default")]] int __dlapi_find_object(void *address, dl_find_object *result) {
	for (const SharedObject *object : initialRepository->loadedObjects) {
		bool found_address = false;
		uintptr_t map_start = UINTPTR_MAX;
		uintptr_t map_end = 0;
		void *eh_frame = nullptr;

		for (size_t j = 0; j < object->phdrCount; j++) {
			auto phdr = reinterpret_cast<elf_phdr *>(
			    reinterpret_cast<uintptr_t>(object->phdrPointer) + j * object->phdrEntrySize
			);
			if (phdr->p_type == DLFO_EH_SEGMENT_TYPE) {
				eh_frame = reinterpret_cast<void *>(object->baseAddress + phdr->p_vaddr);
				continue;
			}

			if (phdr->p_type != PT_LOAD)
				continue;

			uintptr_t start = object->baseAddress + phdr->p_vaddr;
			uintptr_t end = start + phdr->p_memsz;
			if (reinterpret_cast<uintptr_t>(address) >= start
			    && reinterpret_cast<uintptr_t>(address) < end)
				found_address = true;

			map_start = std::min(map_start, start);
			map_end = std::max(map_end, end);
		}

		if (!found_address)
			continue;

		if (object->inLinkMap)
			result->dlfo_link_map = (link_map *)&object->linkMap;
		else
			result->dlfo_link_map = nullptr;

		result->dlfo_flags = 0;
		result->dlfo_eh_frame = eh_frame;
		result->dlfo_map_start = reinterpret_cast<void *>(map_start);
		result->dlfo_map_end = reinterpret_cast<void *>(map_end);

// TODO: fill these fields with proper values
#if DLFO_STRUCT_HAS_EH_DBASE
		mlibc::infoLogger()
		    << "mlibc: _dl_find_object dlfo_eh_dbase is not implemented and always returns NULL"
		    << frg::endlog;
		result->dlfo_eh_dbase = nullptr;
#endif // DLFO_STRUCT_HAS_EH_DBASE
#if DLFO_STRUCT_HAS_EH_COUNT
		mlibc::infoLogger()
		    << "mlibc: _dl_find_object dlfo_eh_count is not implemented and always returns 0"
		    << frg::endlog;
		result->dlfo_eh_count = 0;
#endif // DLFO_STRUCT_HAS_EH_COUNT

		return 0;
	}

	return -1;
}

#if !defined(MLIBC_STATIC_BUILD)
extern "C" [[gnu::visibility("default"), gnu::alias("__dlapi_find_object")]] int _dl_find_object(void *address, dl_find_object *result);
#endif

#endif // __MLIBC_GLIBC_OPTION

uintptr_t *rtld_auxvector() {
	// Find the auxiliary vector by skipping args and environment.
	auto aux = entryStack;
	aux += *aux + 1; // Skip argc and all arguments
	__ensure(!*aux);
	aux++;
	while(*aux) // Now, we skip the environment.
		aux++;
	aux++;

	return aux;
}

// XXX(qookie):
// This is here because libgcc will call into __getauxval on glibc Linux
// (which is what it believes we are due to the aarch64-linux-gnu toolchain)
// in order to find AT_HWCAP to discover if LSE atomics are supported.
//
// This is not necessary on a custom Linux toolchain and is purely an artifact of
// using the host toolchain.

// __gnu_linux__ is the define checked by libgcc
#if defined(__aarch64__) && defined(__gnu_linux__) && !defined(MLIBC_STATIC_BUILD)

extern "C" unsigned long __getauxval(unsigned long type) {
	auto aux = rtld_auxvector();
	__ensure(aux);

	// Parse the auxiliary vector.
	while(true) {
		auto value = aux + 1;
		if(*aux == AT_NULL) {
			return 0;
		}else if(*aux == type) {
			return *value;
		}
		aux += 2;
	}
}

#endif

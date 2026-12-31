#include <mlibc/arch-defs.hpp>
#include <stdint.h>
#include <string.h>

// keep a list of optional generic relocation types
enum {
	R_OFFSET =  (uintptr_t) -1,
};


#include <frg/manual_box.hpp>
#include <frg/scope_exit.hpp>
#include <frg/small_vector.hpp>
#include <frg/unique.hpp>
#include <mlibc/all-sysdeps.hpp>
#include <mlibc/allocator.hpp>
#include <mlibc/debug.hpp>
#include <mlibc/rtld-abi.hpp>
#include <mlibc/rtld-config.hpp>
#include <mlibc/thread.hpp>
#include <abi-bits/fcntl.h>
#include <internal-config.h>

#include "elf.hpp"
#include "linker.hpp"
#ifdef MLIBC_GULTALL_SHARED_RTLD
#include "gultall.hpp"
#include <limits.h>
#endif

#if !MLIBC_MMAP_ALLOCATE_DSO
uintptr_t libraryBase = 0x41000000;
#endif

constexpr bool eagerBinding = true;

#if defined(__x86_64__) || defined(__i386__)
constexpr inline bool tlsAboveTp = false;
constexpr inline uintptr_t tlsOffsetFromTp = 0;
#elif defined(__aarch64__)
constexpr inline bool tlsAboveTp = true;
constexpr inline uintptr_t tlsOffsetFromTp = 16;
#elif defined(__riscv)
constexpr inline bool tlsAboveTp = true;
constexpr inline uintptr_t tlsOffsetFromTp = 0;
#elif defined(__m68k__)
constexpr inline bool tlsAboveTp = true;
constexpr inline ptrdiff_t tlsOffsetFromTp = -0x7000;
#elif defined(__loongarch64)
constexpr inline bool tlsAboveTp = true;
constexpr inline uintptr_t tlsOffsetFromTp = 0;
#else
#	error Unknown architecture
#endif

extern DebugInterface globalDebugInterface;
extern uintptr_t __stack_chk_guard;
extern mlibc::RtldConfig rtldConfig;

extern frg::manual_box<frg::small_vector<frg::string_view, MLIBC_NUM_DEFAULT_LIBRARY_PATHS, MemoryAllocator>> libraryPaths;
extern frg::manual_box<frg::vector<frg::string_view, MemoryAllocator>> preloads;

#if MLIBC_STATIC_BUILD
extern "C" size_t __init_array_start[];
extern "C" size_t __init_array_end[];
extern "C" size_t __fini_array_start[];
extern "C" size_t __fini_array_end[];
extern "C" size_t __preinit_array_start[];
extern "C" size_t __preinit_array_end[];

extern "C" const elf_rela __rela_iplt_start[] __attribute__((weak));
extern "C" const elf_rela __rela_iplt_end[] __attribute__((weak));
extern "C" const elf_rel __rel_iplt_start[] __attribute__((weak));
extern "C" const elf_rel __rel_iplt_end[] __attribute__((weak));
#endif

size_t tlsMaxAlignment = 16;

// This is the global "resolution timestamp" (RTS) counter.
// It is incremented each time __dlapi_open() (i.e. dlopen()) is called.
// Each DSO stores its objectRts (i.e. RTS at the time the object was loaded).
// DSOs in the global scope also store a globalRts (i.e. RTS at the time the
// object became global). This mechanism is used to determine which
// part of the global scope is considered for symbol resolution.
uint64_t rtsCounter = 2;

namespace {

unsigned long getauxval(unsigned long type) {
	auto aux = reinterpret_cast<uintptr_t *>(rtld_auxvector());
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

#if defined(__riscv)

#include <sys/hwprobe.h>

int __riscv_hwprobe(struct riscv_hwprobe *pairs, size_t pair_count, size_t cpusetsize, cpu_set_t *cpus, unsigned int flags) {
	return mlibc::sysdep_or_enosys<RiscvHwprobe>(pairs, pair_count, cpusetsize, cpus, flags);
}

#endif

elf_addr handleIfunc(elf_addr addr) {
	#if defined(__aarch64__)
		auto hwcap = getauxval(AT_HWCAP);

		ifunc_arg ifunc_arg = {
			._size = sizeof(ifunc_arg),
			._hwcap = hwcap,
		#if defined(AT_HWCAP2)
			._hwcap2 = getauxval(AT_HWCAP2),
		#else
			._hwcap2 = 0,
		#endif
		#if defined(AT_HWCAP3)
			._hwcap3 = getauxval(AT_HWCAP3),
		#else
			._hwcap3 = 0,
		#endif
		#if defined(AT_HWCAP4)
			._hwcap4 = getauxval(AT_HWCAP4),
		#else
			._hwcap4 = 0,
		#endif
		};

		return reinterpret_cast<ifunc_handler>(addr)(hwcap | (1ULL << 62), &ifunc_arg);
	#elif defined(__riscv)
		auto hwcap = getauxval(AT_HWCAP);
		return reinterpret_cast<ifunc_handler>(addr)
			(hwcap, &__riscv_hwprobe, nullptr);
	#elif defined(__loongarch64)
		ifunc_arg ifunc_arg = {
			._size = sizeof(ifunc_arg),
			._hwcap = getauxval(AT_HWCAP),
		};
		return reinterpret_cast<ifunc_handler>(addr)(&ifunc_arg);
	#elif defined(__i386__) || defined(__x86_64__) || defined(__m68k__)
		return reinterpret_cast<ifunc_handler>(addr)();
	#endif
}

} // namespace

#ifndef MLIBC_GULTALL_SHARED_RTLD
bool trySeek(int fd, int64_t offset) {
	off_t noff;
	return mlibc::sysdep<Seek>(fd, offset, SEEK_SET, &noff) == 0;
}

bool tryReadExactly(int fd, void *data, size_t length) {
	size_t offset = 0;
	while(offset < length) {
		ssize_t chunk;
		if(mlibc::sysdep<Read>(fd, reinterpret_cast<char *>(data) + offset,
				length - offset, &chunk))
			return false;
		if (chunk > 0)
			offset += chunk;
		else
			return false;
	}
	__ensure(offset == length);
	return true;
}

void closeOrDie(int fd) {
	if(mlibc::sysdep<Close>(fd))
		__ensure(!"sys_close() failed");
}

// On sysdeps that do not implement `Stat` objects are deduplicated by name alone.
bool tryFileId(int fd, dev_t *dev, ino_t *ino) {
	struct stat st;
	if (mlibc::sysdep_or_enosys<Stat>(mlibc::fsfd_target::fd, fd, "", 0, &st))
		return false;
	*dev = st.st_dev;
	*ino = st.st_ino;
	return true;
}

#endif

uintptr_t alignUp(uintptr_t address, size_t align) {
	return (address + align - 1) & ~(align - 1);
}

// --------------------------------------------------------
// ObjectRepository
// --------------------------------------------------------

ObjectRepository::ObjectRepository()
: loadedObjects{getAllocator()},
	dependencyQueue{getAllocator()},
	_nameMap{frg::hash<frg::string_view>{}, getAllocator()},
	_destructQueue{getAllocator()} {}

SharedObject *ObjectRepository::injectObjectFromDts(frg::string_view name,
		frg::string<MemoryAllocator> path, uintptr_t base_address,
		elf_dyn *dynamic, uint64_t rts) {
	__ensure(!findLoadedObject(name));

	auto object = frg::construct<SharedObject>(getAllocator(),
		name.data(), std::move(path), false, globalScope.get(), rts);
	object->baseAddress = base_address;
	object->dynamic = dynamic;
	_parseDynamic(object);
	_parseVerdef(object);

	object->wasVisited = true;
	dependencyQueue.push_back(object);
	_addLoadedObject(object);

	return object;
}

SharedObject *ObjectRepository::injectObjectFromPhdrs(frg::string_view name,
		frg::string<MemoryAllocator> path, void *phdr_pointer,
		size_t phdr_entry_size, size_t num_phdrs, void *entry_pointer,
		uint64_t rts) {
	__ensure(!findLoadedObject(name));

	auto object = frg::construct<SharedObject>(getAllocator(),
		name.data(), std::move(path), true, globalScope.get(), rts);
	_fetchFromPhdrs(object, phdr_pointer, phdr_entry_size, num_phdrs, entry_pointer);
	_parseDynamic(object);
	_parseVerdef(object);

	object->wasVisited = true;
	dependencyQueue.push_back(object);
	_addLoadedObject(object);

	return object;
}

SharedObject *ObjectRepository::injectStaticObject(frg::string_view name,
		frg::string<MemoryAllocator> path, void *phdr_pointer,
		size_t phdr_entry_size, size_t num_phdrs, void *entry_pointer,
		uint64_t rts) {
	__ensure(!findLoadedObject(name));
	auto object = frg::construct<SharedObject>(getAllocator(),
		name.data(), std::move(path), true, globalScope.get(), rts);
	_fetchFromPhdrs(object, phdr_pointer, phdr_entry_size, num_phdrs, entry_pointer);

#if MLIBC_STATIC_BUILD
	object->initArray = reinterpret_cast<InitFuncPtr*>(__init_array_start);
	object->initArraySize = static_cast<size_t>((uintptr_t)__init_array_end -
			(uintptr_t)__init_array_start);
	object->finiArray = reinterpret_cast<InitFuncPtr*>(__fini_array_start);
	object->finiArraySize = static_cast<size_t>((uintptr_t)__fini_array_end -
			(uintptr_t)__fini_array_start);
	object->preInitArray = reinterpret_cast<InitFuncPtr*>(__preinit_array_start);
	object->preInitArraySize = static_cast<size_t>((uintptr_t)__preinit_array_end -
			(uintptr_t)__preinit_array_start);
#endif

	_addLoadedObject(object);

	return object;
}

#ifndef MLIBC_GULTALL_SHARED_RTLD
frg::expected<LinkerError, SharedObject *> ObjectRepository::requestObjectWithName(frg::string_view name,
		SharedObject *origin, Scope *localScope, bool createScope, uint64_t rts) {
	if (auto obj = findLoadedObject(name))
		return obj;

	auto tryToOpen = [&] (const char *path) -> frg::optional<int> {
		int fd;
		if(auto x = mlibc::sysdep<Open>(path, O_RDONLY, 0, &fd); x) {
			return frg::null_opt;
		}
		return fd;
	};

	// TODO(arsen): this process can probably undergo heavy optimization, by
	// preprocessing the rpath only once on parse
	auto processRpath = [&] (frg::string_view path)
	-> frg::expected<LinkerError, frg::tuple<frg::string<MemoryAllocator>, int>> {
		frg::string<MemoryAllocator> sPath { getAllocator() };
		if (path.starts_with("$ORIGIN")) {
			frg::string_view dirname = origin->path;
			auto lastsl = dirname.find_last('/');
			if (lastsl != size_t(-1)) {
				dirname = dirname.sub_string(0, lastsl);
			} else {
				dirname = ".";
			}
			sPath = frg::string<MemoryAllocator>{ getAllocator(), dirname };
			sPath += path.sub_string(7, path.size() - 7);
		} else {
			sPath = frg::string<MemoryAllocator>{ getAllocator(), path };
		}
		if (sPath[sPath.size() - 1] != '/') {
			sPath += '/';
		}
		sPath += name;

		if (rtldConfig.debugVerbose)
			mlibc::infoLogger() << "rtld: trying in rpath " << sPath << frg::endlog;

		auto fd = tryToOpen(sPath.data());
		if (!fd)
			return LinkerError::notFound;
		if (rtldConfig.debugVerbose)
			mlibc::infoLogger() << "rtld: found in rpath" << frg::endlog;
		return frg::tuple { std::move(sPath), fd.value() };
	};

	if (createScope) {
		__ensure(localScope == nullptr);

		// TODO: Free this when the scope is no longer needed.
		localScope = frg::construct<Scope>(getAllocator());
	}

	// Avoid leaking the localScope on error returns
	frg::scope_exit localScopeGuard{[&]{
		if (createScope)
			frg::destruct(getAllocator(), localScope);
	}};

	__ensure(localScope != nullptr);

	frg::expected<LinkerError, frg::unique_ptr<SharedObject, MemoryAllocator>> res = LinkerError::notFound;

	auto trySharedObjectSetup = [&] (frg::string<MemoryAllocator> path, int fd) -> frg::expected<LinkerError, frg::unique_ptr<SharedObject, MemoryAllocator>> {
		auto object = frg::make_unique<SharedObject>(getAllocator(),
			name.data(), std::move(path), false, localScope, rts);

		auto result = _fetchFromFile(object.get(), fd);
		closeOrDie(fd);
		if(!result) {
			if (rtldConfig.debugVerbose)
				mlibc::infoLogger() << "rtld: failed to open " << name << frg::endlog;
			return result.error();
		}
		return object;
	};

	if (origin && origin->runPath) {
		size_t start = 0;
		size_t idx = 0;
		frg::string_view rpath { origin->runPath };

		auto next = [&] () {
			idx = rpath.find_first(':', start);
			if (idx == (size_t)-1)
				idx = rpath.size();
		};

		for (next(); idx < rpath.size(); next()) {
			auto path = rpath.sub_string(start, idx - start);
			start = idx + 1;
			auto rpathResult = processRpath(path);
			if (rpathResult) {
				res = trySharedObjectSetup(rpathResult.value().get<0>(), rpathResult.value().get<1>());
				if (res)
					break;
				// continue on loading failures, as we want to use the first compatible DSO we
				// find; this can occur e.g. on multilib systems, where DSOs of the wrong
				// architecture can be present.
			}
		}
		if (!res) {
			auto path = rpath.sub_string(start, rpath.size() - start);
			auto rpathResult = processRpath(path);
			if (rpathResult)
				res = trySharedObjectSetup(rpathResult.value().get<0>(), rpathResult.value().get<1>());
		}
	} else if (rtldConfig.debug) {
		mlibc::infoLogger() << "rtld: no rpath set for object" << frg::endlog;
	}

	for(size_t i = 0; i < libraryPaths->size() && !res; i++) {
		auto ldPath = (*libraryPaths)[i];
		auto path = frg::string<MemoryAllocator>{getAllocator(), ldPath} + '/' + name;
		if(rtldConfig.debug)
			mlibc::infoLogger() << "rtld: Trying to load " << name << " from ldpath " << ldPath << "/" << frg::endlog;

		auto fd = tryToOpen(path.data());
		if(fd) {
			res = trySharedObjectSetup(path, fd.value());
			if (res)
				break;
			// continue on loading failures, as we want to use the first compatible DSO we find;
			// this can occur e.g. on multilib systems, where DSOs of the wrong architecture can
			// be present.
		}
	}

	if(!res)
		return res.error();

	// the localScope is used by the SharedObject
	localScopeGuard.release();
	auto object = res.value().release();

	_parseDynamic(object);
	_parseVerdef(object);
	_addLoadedObject(object);

	return object;
}

frg::expected<LinkerError, SharedObject *> ObjectRepository::requestObjectAtPath(frg::string_view path,
		Scope *localScope, bool createScope, uint64_t rts) {
	auto lastSlash = path.find_last('/');
	auto name = path;
	if (lastSlash != static_cast<size_t>(-1))
		name = name.sub_string(lastSlash + 1, path.size() - (lastSlash + 1));

	for (auto obj : loadedObjects) {
		if (frg::string_view{obj->path} == path)
			return obj;
		if (obj->soName && name == obj->soName)
			return obj;
	}

	if (createScope) {
		__ensure(localScope == nullptr);

		// TODO: Free this when the scope is no longer needed.
		localScope = frg::construct<Scope>(getAllocator());
	}

	__ensure(localScope != nullptr);

	auto object = frg::construct<SharedObject>(getAllocator(),
		name.data(), path.data(), false, localScope, rts);

	frg::string<MemoryAllocator> no_prefix(getAllocator(), path);

	int fd;
	if(mlibc::sysdep<Open>((no_prefix + '\0').data(), O_RDONLY, 0, &fd)) {
		frg::destruct(getAllocator(), object);
		return LinkerError::notFound;
	}

	// A different path can still resolve to an already-loaded object. Deduplicate on the file's device/inode.
	dev_t dev;
	ino_t ino;
	if (tryFileId(fd, &dev, &ino)) {
		if (auto existing = findObjectByFileId(dev, ino)) {
			closeOrDie(fd);
			frg::destruct(getAllocator(), object);
			return existing;
		}
	}

	auto result = _fetchFromFile(object, fd);
	closeOrDie(fd);
	if(!result) {
		frg::destruct(getAllocator(), object);
		return result.error();
	}

	_parseDynamic(object);
	_parseVerdef(object);
	_addLoadedObject(object);

	return object;
}

#endif
frg::expected<LinkerError, void> ObjectRepository::discoverDependenciesFromLoadedObject(SharedObject *object) {
	auto result = _discoverDependencies(object, object->localScope, object->objectRts);
	if(!result)
		return result.error();
	_parseVerneed(object);
	return frg::success;
}

SharedObject *ObjectRepository::findCaller(void *addr) {
	uintptr_t target = reinterpret_cast<uintptr_t>(addr);

	for (auto object : loadedObjects) {
		// Search all PT_LOAD segments for the specified address.
		for(size_t j = 0; j < object->phdrCount; j++) {
			auto phdr = (elf_phdr *)((uintptr_t)object->phdrPointer + j * object->phdrEntrySize);
			if (phdr->p_type == PT_LOAD) {
				uintptr_t start = object->baseAddress + phdr->p_vaddr;
				uintptr_t end = start + phdr->p_memsz;
				if (start <= target && target < end)
					return object;
			}
		}
	}

	return nullptr;
}

SharedObject *ObjectRepository::findLoadedObject(frg::string_view name) {
	auto it = _nameMap.get(name);
	if (it)
		return *it;

	for (auto object : loadedObjects) {
		// See if any object has a matching SONAME.
		if (object->soName && name == object->soName)
			return object;
	}

	return nullptr;
}

SharedObject *ObjectRepository::findObjectByFileId(dev_t dev, ino_t ino) {
	for (auto object : loadedObjects) {
#ifdef MLIBC_GULTALL_SHARED_RTLD
		if (object->closing)
			continue;
#endif
		if (object->hasFileId && object->fileDev == dev && object->fileIno == ino)
			return object;
	}

	return nullptr;
}

bool ObjectRepository::reserveDestructQueue(size_t additional) {
	size_t capacity;
	return !__builtin_add_overflow(_destructQueue.size(), additional, &capacity)
			&& _destructQueue.try_reserve(capacity);
}

void ObjectRepository::addObjectToDestructQueue(SharedObject *object) {
	_destructQueue.push(object);
}

void doDestruct(SharedObject *object);

void ObjectRepository::destructObjects() {
	while (_destructQueue.size() > 0) {
		auto top = _destructQueue.back();
		doDestruct(top);
		_destructQueue.pop();
	}
}

#ifdef MLIBC_GULTALL_SHARED_RTLD
static void eraseObject(frg::vector<SharedObject *, MemoryAllocator> &objects,
		SharedObject *object) {
	size_t retained = 0;
	for (auto candidate : objects)
		if (candidate != object)
			objects[retained++] = candidate;
	objects.resize(retained);
}

void ObjectRepository::discardGultallObject(SharedObject *object) {
	retireGultallTls(object);
	if (object->inLinkMap) {
		auto &link = object->linkMap;
		if (link.prev)
			link.prev->next = link.next;
		if (link.next)
			link.next->prev = link.prev;
	}
	auto scope = object->localScope;
	bool scopeReferenced = scope == globalScope.get();
	eraseObject(globalScope->_objects, object);
	eraseObject(dependencyQueue, object);
	eraseObject(_destructQueue, object);
	eraseObject(loadedObjects, object);
	for (auto candidate : loadedObjects) {
		if (candidate->localScope != globalScope.get())
			eraseObject(candidate->localScope->_objects, object);
		scopeReferenced |= candidate->localScope == scope;
	}
	if (!scopeReferenced)
		frg::destruct(getAllocator(), scope);
	auto base = object->reservationBase;
	auto bytes = object->reservationSize;
	frg::destruct(getAllocator(), object);
	if (bytes && pd_native_munmap(base, bytes))
		__ensure(!"rtld: failed to release an image reservation");
}

void ObjectRepository::finalizeGultallClosing() {
	for (size_t i = _destructQueue.size(); i; --i) {
		auto object = _destructQueue[i - 1];
		if (object->closing)
			doDestruct(object);
	}
}
#endif

// --------------------------------------------------------
// ObjectRepository: Fetching methods.
// --------------------------------------------------------

void ObjectRepository::_fetchFromPhdrs(SharedObject *object, void *phdr_pointer,
		size_t phdr_entry_size, size_t phdr_count, void *entry_pointer) {
	__ensure(object->isMainObject);
	object->phdrPointer = phdr_pointer;
	object->phdrEntrySize = phdr_entry_size;
	object->phdrCount = phdr_count;
	if(rtldConfig.debugVerbose)
		mlibc::infoLogger() << "rtld: Loading " << object->name << frg::endlog;

	// Note: the entry pointer is absolute and not relative to the base address.
	object->entry = entry_pointer;

	frg::optional<ptrdiff_t> dynamic_offset;
	frg::optional<ptrdiff_t> tls_offset;

	// segments are already mapped, so we just have to find the dynamic section
	for(size_t i = 0; i < phdr_count; i++) {
		auto phdr = (elf_phdr *)((uintptr_t)phdr_pointer + i * phdr_entry_size);
		switch(phdr->p_type) {
		case PT_PHDR:
			// Determine the executable's base address (in the PIE case) by comparing
			// the PHDR segment's load address against it's address in the ELF file.
			object->baseAddress = reinterpret_cast<uintptr_t>(phdr_pointer) - phdr->p_vaddr;
			if(rtldConfig.debugVerbose)
				mlibc::infoLogger() << "rtld: Executable is loaded at "
						<< (void *)object->baseAddress << frg::endlog;
			break;
		case PT_DYNAMIC:
			dynamic_offset = phdr->p_vaddr;
			break;
		case PT_TLS: {
			object->tlsSegmentSize = phdr->p_memsz;
			object->tlsAlignment = phdr->p_align;
			object->tlsImageSize = phdr->p_filesz;
			tls_offset = phdr->p_vaddr;
			break;
		case PT_INTERP:
			object->interpreterPath = frg::string<MemoryAllocator>{
				(char*)(object->baseAddress + phdr->p_vaddr),
					getAllocator()
			};
		} break;
		default:
			//FIXME warn about unknown phdrs
			break;
		}
	}

	if(dynamic_offset)
		object->dynamic = (elf_dyn *)(object->baseAddress + *dynamic_offset);
	if(tls_offset)
		object->tlsImagePtr = (void *)(object->baseAddress + *tls_offset);
}


#ifndef MLIBC_GULTALL_SHARED_RTLD
frg::expected<LinkerError, void> ObjectRepository::_fetchFromFile(SharedObject *object, int fd) {
	__ensure(!object->isMainObject);

	if (tryFileId(fd, &object->fileDev, &object->fileIno))
		object->hasFileId = true;

	// read the elf file header
	elf_ehdr ehdr;
	if(!tryReadExactly(fd, &ehdr, sizeof(elf_ehdr)))
		return LinkerError::fileTooShort;

	if(ehdr.e_ident[0] != 0x7F
			|| ehdr.e_ident[1] != 'E'
			|| ehdr.e_ident[2] != 'L'
			|| ehdr.e_ident[3] != 'F')
		return LinkerError::notElf;

	if((ehdr.e_type != ET_EXEC && ehdr.e_type != ET_DYN)
			|| ehdr.e_machine != ELF_MACHINE
			|| ehdr.e_ident[EI_CLASS] != ELF_CLASS)
		return LinkerError::wrongElfType;

	// read the elf program headers
	auto phdr_buffer = (char *)getAllocator().allocate(ehdr.e_phnum * ehdr.e_phentsize);
	if(!phdr_buffer)
		return LinkerError::outOfMemory;

	if(!trySeek(fd, ehdr.e_phoff)) {
		getAllocator().deallocate(phdr_buffer, ehdr.e_phnum * ehdr.e_phentsize);
		return LinkerError::invalidProgramHeader;
	}
	if(!tryReadExactly(fd, phdr_buffer, ehdr.e_phnum * ehdr.e_phentsize)) {
		getAllocator().deallocate(phdr_buffer, ehdr.e_phnum * ehdr.e_phentsize);
		return LinkerError::invalidProgramHeader;
	}

	object->phdrPointer = phdr_buffer;
	object->phdrCount = ehdr.e_phnum;
	object->phdrEntrySize = ehdr.e_phentsize;

	// Allocate virtual address space for the DSO.
	constexpr size_t hugeSize = 0x200000;

	uintptr_t highest_address = 0;
	for(int i = 0; i < ehdr.e_phnum; i++) {
		auto phdr = (elf_phdr *)(phdr_buffer + i * ehdr.e_phentsize);

		if(phdr->p_type != PT_LOAD)
			continue;

		auto limit = phdr->p_vaddr + phdr->p_memsz;
		if(limit > highest_address)
			highest_address = limit;
	}

	__ensure(!(object->baseAddress & (hugeSize - 1)));

	highest_address = (highest_address + mlibc::page_size - 1) & ~(mlibc::page_size - 1);

#if MLIBC_MMAP_ALLOCATE_DSO
	void *mappedAddr = nullptr;

	if (mlibc::sysdep<VmMap>(nullptr,
			highest_address - object->baseAddress, PROT_NONE,
			MAP_PRIVATE | MAP_ANONYMOUS, -1, 0, &mappedAddr)) {
		mlibc::infoLogger() << "sys_vm_map failed when allocating address space for DSO \""
				<< object->name << "\""
				<< ", base " << (void *)object->baseAddress
				<< ", requested " << (highest_address - object->baseAddress) << " bytes"
				<< frg::endlog;
		getAllocator().deallocate(phdr_buffer, ehdr.e_phnum * ehdr.e_phentsize);
		return LinkerError::outOfMemory;
	}

	object->baseAddress = reinterpret_cast<uintptr_t>(mappedAddr);
#else
	object->baseAddress = libraryBase;
	libraryBase += (highest_address + (hugeSize - 1)) & ~(hugeSize - 1);
#endif

	if(rtldConfig.debug)
		mlibc::infoLogger() << "rtld: Loading " << object->name
				<< " at " << (void *)object->baseAddress << frg::endlog;

	// Load all segments.
	constexpr size_t pageSize = 0x1000;
	for(int i = 0; i < ehdr.e_phnum; i++) {
		auto phdr = (elf_phdr *)(phdr_buffer + i * ehdr.e_phentsize);

		if(phdr->p_type == PT_LOAD) {
			size_t misalign = phdr->p_vaddr & (pageSize - 1);
			if(!phdr->p_memsz)
				continue;
			__ensure(phdr->p_memsz >= phdr->p_filesz);

			// If the following condition is violated, we cannot use mmap() the segment;
			// however, GCC only generates ELF files that satisfy this.
			__ensure(misalign == (phdr->p_offset & (pageSize - 1)));

			auto map_address = object->baseAddress + phdr->p_vaddr - misalign;
			auto backed_map_size = (phdr->p_filesz + misalign + pageSize - 1) & ~(pageSize - 1);
			auto total_map_size = (phdr->p_memsz + misalign + pageSize - 1) & ~(pageSize - 1);
			auto initial_prot = PROT_READ | PROT_WRITE;

			int prot = 0;
			if(phdr->p_flags & PF_R)
				prot |= PROT_READ;
			if(phdr->p_flags & PF_W)
				prot |= PROT_WRITE;
			if(phdr->p_flags & PF_X)
				prot |= PROT_EXEC;

		#if MLIBC_MAP_DSO_SEGMENTS
			// we can avoid the vm_protect call if we don't have to write to the segment
			if(phdr->p_memsz == phdr->p_filesz)
				initial_prot = prot;

			void *map_pointer;
			if(mlibc::sysdep<VmMap>(reinterpret_cast<void *>(map_address),
					backed_map_size, initial_prot,
					MAP_PRIVATE | MAP_FIXED, fd, phdr->p_offset - misalign, &map_pointer))
				__ensure(!"sys_vm_map failed");
			if(total_map_size > backed_map_size)
				if(mlibc::sysdep<VmMap>(reinterpret_cast<void *>(map_address + backed_map_size),
						total_map_size - backed_map_size, initial_prot,
						MAP_PRIVATE | MAP_FIXED | MAP_ANONYMOUS, -1, 0, &map_pointer))
					__ensure(!"sys_vm_map failed");

			if constexpr (mlibc::IsImplemented<VmReadahead>) {
				if(mlibc::sysdep_or_enosys<VmReadahead>(reinterpret_cast<void *>(map_address),
						backed_map_size))
					mlibc::infoLogger() << "mlibc: sys_vm_readahead() failed in ld.so"
							<< frg::endlog;
			}

			// Clear the trailing area at the end of the backed mapping.
			// We do not clear the leading area; programs are not supposed to access it.
			memset(reinterpret_cast<void *>(map_address + misalign + phdr->p_filesz),
					0, phdr->p_memsz - phdr->p_filesz);
		#else
			(void)backed_map_size;

			void *map_pointer;
			if(mlibc::sysdep<VmMap>(reinterpret_cast<void *>(map_address),
					total_map_size, initial_prot,
					MAP_PRIVATE | MAP_FIXED | MAP_ANONYMOUS, -1, 0, &map_pointer))
				__ensure(!"sys_vm_map failed");

			__ensure(trySeek(fd, phdr->p_offset));
			__ensure(tryReadExactly(fd, reinterpret_cast<char *>(map_address) + misalign,
					phdr->p_filesz));
		#endif
			if(initial_prot != prot) {
				if constexpr (!mlibc::IsImplemented<VmProtect>)
					__ensure(!"sys_vm_protect not provided");

				if (mlibc::sysdep_or_panic<VmProtect>(reinterpret_cast<void *>(map_address), total_map_size, prot))
					__ensure(!"sys_vm_protect failed");
			}
		}else if(phdr->p_type == PT_TLS) {
			object->tlsSegmentSize = phdr->p_memsz;
			object->tlsAlignment = phdr->p_align;
			object->tlsImageSize = phdr->p_filesz;
			object->tlsImagePtr = (void *)(object->baseAddress + phdr->p_vaddr);
		}else if(phdr->p_type == PT_DYNAMIC) {
			object->dynamic = (elf_dyn *)(object->baseAddress + phdr->p_vaddr);
		}else if(phdr->p_type == PT_INTERP
				|| phdr->p_type == PT_PHDR
				|| phdr->p_type == PT_NOTE
				|| phdr->p_type == PT_RISCV_ATTRIBUTES
				|| phdr->p_type == PT_GNU_EH_FRAME
				|| phdr->p_type == PT_GNU_RELRO
				|| phdr->p_type == PT_GNU_STACK
				|| phdr->p_type == PT_GNU_PROPERTY) {
			// ignore the phdr
		}else{
			mlibc::panicLogger() << "Unexpected PHDR type 0x"
					<< frg::hex_fmt(phdr->p_type) << " in DSO " << object->name << frg::endlog;
		}
	}

	return frg::success;
}

// --------------------------------------------------------
#endif

// ObjectRepository: Parsing methods.
// --------------------------------------------------------

#ifdef MLIBC_GULTALL_SHARED_RTLD

size_t SharedObject::loadBytes(size_t imageOffset, unsigned flags) const {
	auto phdr = static_cast<const elf_phdr *>(phdrPointer);
	for (size_t i = 0; i < phdrCount; ++i) {
		const auto &p = phdr[i];
		if (p.p_type == PT_LOAD && (p.p_flags & flags) == flags
				&& imageOffset >= p.p_vaddr && imageOffset - p.p_vaddr < p.p_memsz)
			return p.p_memsz - (imageOffset - p.p_vaddr);
	}
	return 0;
}

void ObjectRepository::clearDiagnostic() {
	unsupportedMetadata = {};
	failedPath[0] = 0;
	failedPathLength = 0;
}

void ObjectRepository::recordFailedPath(frg::string_view path) {
	size_t copy = path.size() < sizeof(failedPath) - 1 ? path.size() : sizeof(failedPath) - 1;
	if (copy)
		memcpy(failedPath, path.data(), copy);
	failedPath[copy] = 0;
	failedPathLength = copy;
}

frg::expected<LinkerError, SharedObject *> ObjectRepository::injectGultallImage(
		const char *name, const char *path, uintptr_t bias, void *phdr, size_t phnum,
		size_t phent, void *entry, bool main, uint64_t dev, uint64_t ino) {
	clearDiagnostic();
	frg::string_view candidatePath{path ? path : name};
	frg::scope_exit recordFailure{[&] { recordFailedPath(candidatePath); }};
	auto storage = getAllocator().allocate(sizeof(SharedObject));
	if (!storage)
		return LinkerError::outOfMemory;
	auto object = new (storage) SharedObject(main, globalScope.get(), 1);
	frg::scope_exit discard{[&] { frg::destruct(getAllocator(), object); }};
	if (!object->name.try_assign(name) || !object->path.try_assign(path))
		return LinkerError::outOfMemory;
	object->baseAddress = bias;
	object->phdrPointer = phdr;
	object->phdrCount = phnum;
	object->phdrEntrySize = phent;
	object->entry = entry;
	object->fileDev = dev;
	object->fileIno = ino;
	object->hasFileId = true;
	object->wasVisited = true;
	auto result = _prepareGultallImage(object);
	if (!result || !dependencyQueue.try_reserve(dependencyQueue.size() + 1)
			|| !loadedObjects.try_reserve(loadedObjects.size() + 1))
		return result ? LinkerError::outOfMemory : result.error();
	dependencyQueue.push_back(object);
	_addLoadedObject(object);
	discard.release();
	recordFailure.release();
	clearDiagnostic();
	return object;
}

static LinkerError imageError(int64_t error) {
	switch (-error) {
	case ENOENT: return LinkerError::notFound;
	case EACCES: return LinkerError::accessDenied;
	case ENOMEM: return LinkerError::outOfMemory;
	case ENOEXEC: return LinkerError::notElf;
	case EOPNOTSUPP: return LinkerError::unsupported;
	default: return LinkerError::invalidProgramHeader;
	}
}

frg::expected<LinkerError, SharedObject *> ObjectRepository::requestObjectAtPath(
		frg::string_view path, Scope *localScope, bool createScope, uint64_t rts) {
	clearDiagnostic();
	frg::scope_exit recordFailure{[&] { recordFailedPath(path); }};
	char resolved[PATH_MAX];
	GultallImageMap mapped{};
	mapped.size = sizeof(mapped);
	mapped.version = 1;
	mapped.path = reinterpret_cast<uintptr_t>(resolved);
	mapped.pathCapacity = sizeof(resolved);
	auto result = pd_image_map(path.data(), path.size(), 0, 0, &mapped);
	if (result)
		return imageError(result);

	frg::scope_exit unmap{[&] {
		if (pd_native_munmap(mapped.base, mapped.bytes))
			__ensure(!"rtld: image_map rollback failed");
	}};

	if (auto existing = findObjectByFileId(mapped.filesystem, mapped.inode)) {
		recordFailure.release();
		clearDiagnostic();
		return existing;
	}

	if (createScope) {
		auto storage = getAllocator().allocate(sizeof(Scope));
		if (!storage)
			return LinkerError::outOfMemory;
		localScope = new (storage) Scope{};
	}
	frg::scope_exit discardScope{[&] {
		if (createScope)
			frg::destruct(getAllocator(), localScope);
	}};

	if (!mapped.pathBytes || mapped.pathBytes >= sizeof(resolved) || resolved[mapped.pathBytes])
		return LinkerError::invalidProgramHeader;
	auto storage = getAllocator().allocate(sizeof(SharedObject));
	if (!storage)
		return LinkerError::outOfMemory;
	frg::string_view admittedPath{resolved, mapped.pathBytes};
	auto lastSlash = admittedPath.find_last('/');
	auto name = lastSlash == size_t(-1) ? admittedPath
			: admittedPath.sub_string(lastSlash + 1, admittedPath.size() - lastSlash - 1);
	auto object = new (storage) SharedObject(false, localScope, rts);
	frg::scope_exit discardObject{[&] { frg::destruct(getAllocator(), object); }};
	if (!object->name.try_assign(name) || !object->path.try_assign(admittedPath))
		return LinkerError::outOfMemory;
	object->baseAddress = mapped.bias;
	object->phdrPointer = reinterpret_cast<void *>(mapped.phdr);
	object->phdrCount = mapped.phnum;
	object->phdrEntrySize = mapped.phent;
	object->reservationBase = mapped.base;
	object->reservationSize = mapped.bytes;
	object->fileDev = mapped.filesystem;
	object->fileIno = mapped.inode;
	object->hasFileId = true;
	auto prepare = _prepareGultallImage(object);
	if (!prepare)
		return prepare.error();
	if (object->soName && frg::string_view{object->soName} == "ld.so") {
		unsupportedMetadata = {"replacement interpreter (SONAME ld.so)"};
		return LinkerError::unsupportedMetadata;
	}
	if (!loadedObjects.try_reserve(loadedObjects.size() + 1))
		return LinkerError::outOfMemory;
	_addLoadedObject(object);
	discardObject.release();
	discardScope.release();
	unmap.release();
	recordFailure.release();
	clearDiagnostic();
	return object;
}

frg::expected<LinkerError, SharedObject *> ObjectRepository::requestObjectWithName(
		frg::string_view name, SharedObject *origin, Scope *localScope, bool createScope, uint64_t rts) {
	clearDiagnostic();
	if (origin && name == "ld.so") {
		auto interpreter = bootstrapInterpreter;
		if (!interpreter) {
			recordFailedPath(name);
			return LinkerError::notFound;
		}
		return interpreter;
	}

	auto loadFrom = [&](frg::string_view dir, frg::string_view suffix)
			-> frg::expected<LinkerError, SharedObject *> {
		char path[PATH_MAX];
		size_t length = 0;
		for (const auto part : {dir, suffix}) {
			if (part.size() >= sizeof(path) - length) {
				recordFailedPath(name);
				return LinkerError::invalidProgramHeader;
			}
			if (part.size() != 0)
				memcpy(path + length, part.data(), part.size());
			length += part.size();
		}
		frg::string_view sep = (length > 0 && path[length - 1] == '/')
				? frg::string_view{""} : frg::string_view{"/"};
		for (const auto part : {sep, name}) {
			if (part.size() >= sizeof(path) - length) {
				recordFailedPath({path, length});
				return LinkerError::invalidProgramHeader;
			}
			if (part.size() != 0)
				memcpy(path + length, part.data(), part.size());
			length += part.size();
		}
		return requestObjectAtPath({path, length}, localScope, createScope, rts);
	};
	if (origin && origin->runPath) {
		const frg::string_view runpath{origin->runPath};
		for (size_t start = 0; ; ) {
			auto end = runpath.find_first(':', start);
			if (end == size_t(-1))
				end = runpath.size();
			auto directory = runpath.sub_string(start, end - start);
			auto suffix = frg::string_view{};
			if (directory.starts_with("$ORIGIN") || directory.starts_with("${ORIGIN}")) {
				const frg::string_view path{origin->path};
				auto slash = path.find_last('/');
				if (slash == size_t(-1)) {
					recordFailedPath(origin->path);
					return LinkerError::invalidProgramHeader;
				}
				size_t token = directory.starts_with("$ORIGIN") ? 7 : 9;
				suffix = directory.sub_string(token, directory.size() - token);
				directory = path.sub_string(0, slash);
			}
			auto found = loadFrom(directory, suffix);
			if (found || found.error() != LinkerError::notFound)
				return found;
			if (end == runpath.size())
				break;
			start = end + 1;
		}
	}
	for (auto directory : *libraryPaths) {
		auto found = loadFrom(directory, {});
		if (found || found.error() != LinkerError::notFound)
			return found;
	}
	clearDiagnostic();
	recordFailedPath(name);
	return LinkerError::notFound;
}
#endif

#ifdef MLIBC_GULTALL_SHARED_RTLD
static bool validRunpath(frg::string_view path) {
	for (size_t start = 0; ; ) {
		auto end = path.find_first(':', start);
		if (end == size_t(-1))
			end = path.size();
		auto part = path.sub_string(start, end - start);
		if (part == "$ORIGIN" || part.starts_with("$ORIGIN/"))
			part = part.sub_string(7, part.size() - 7);
		else if (part == "${ORIGIN}" || part.starts_with("${ORIGIN}/"))
			part = part.sub_string(9, part.size() - 9);
		else if (!part.starts_with("/"))
			return false;
		if (part.find_first('$') != size_t(-1))
			return false;
		if (end == path.size())
			return true;
		start = end + 1;
	}
}

static frg::optional<size_t> validateSymbolHash(SharedObject *object, size_t hash,
		bool gnu, size_t maxSymbols) {
	size_t bytes = object->loadBytes(hash, PF_R);
	uintptr_t address = object->baseAddress + hash;
	if (address < object->baseAddress || address % alignof(uint32_t))
		return frg::null_opt;
	if (!gnu) {
		if (bytes < sizeof(SystemVHashTableHeader))
			return frg::null_opt;
		auto header = reinterpret_cast<const SystemVHashTableHeader *>(address);
		size_t count = header->nChain, buckets = header->nBuckets;
		if (!buckets || !count || count > maxSymbols
				|| buckets + count > (bytes - sizeof(*header)) / sizeof(uint32_t))
			return frg::null_opt;
		auto table = reinterpret_cast<const uint32_t *>(header + 1);
		auto chains = table + buckets;
		size_t visits = 0;
		for (size_t i = 0; i < buckets; ++i)
			for (size_t sym = table[i]; sym; sym = chains[sym])
				if (sym >= count || ++visits >= count)
					return frg::null_opt;
		return count;
	}
	if (bytes < sizeof(GnuHashTableHeader) || address % alignof(elf_addr))
		return frg::null_opt;
	auto header = reinterpret_cast<const GnuHashTableHeader *>(address);
	size_t bloom = header->bloomSize, buckets = header->nBuckets, offset = header->symbolOffset;
	bytes -= sizeof(*header);
	if (!buckets || !bloom || bloom > bytes / sizeof(elf_addr)
			|| (bloom & (bloom - 1)) || header->bloomShift >= 32 || offset > maxSymbols)
		return frg::null_opt;
	bytes -= bloom * sizeof(elf_addr);
	if (buckets > bytes / sizeof(uint32_t))
		return frg::null_opt;
	auto table = reinterpret_cast<const uint32_t *>(
			reinterpret_cast<const elf_addr *>(header + 1) + bloom);
	auto chains = table + buckets;
	size_t chainCount = bytes / sizeof(uint32_t) - buckets, count = offset, visits = 0;
	for (size_t i = 0; i < buckets; ++i) {
		size_t sym = table[i];
		if (!sym)
			continue;
		while (true) {
			if (sym < offset || sym >= maxSymbols || sym - offset >= chainCount
					|| ++visits > maxSymbols - offset)
				return frg::null_opt;
			if (sym >= count)
				count = sym + 1;
			if (chains[sym++ - offset] & 1)
				break;
		}
	}
	return count;
}

frg::expected<LinkerError, void> ObjectRepository::_prepareGultallImage(SharedObject *o) {
	auto unsupported = [&](const char *feature, uint64_t value = 0, bool numeric = false) {
		unsupportedMetadata = {feature, value, numeric};
		return LinkerError::unsupportedMetadata;
	};

	if (o->phdrEntrySize != sizeof(elf_phdr) || !o->phdrCount)
		return LinkerError::invalidProgramHeader;
	auto load = [&](size_t offset, size_t bytes, unsigned flags, size_t alignment) -> void * {
		uintptr_t address = o->baseAddress + offset;
		if (bytes > o->loadBytes(offset, flags) || address < o->baseAddress || address % alignment)
			return nullptr;
		return reinterpret_cast<void *>(address);
	};
	size_t dynamicBytes = 0;
	for (size_t i = 0; i < o->phdrCount; ++i) {
		const auto &p = static_cast<const elf_phdr *>(o->phdrPointer)[i];
		switch (p.p_type) {
		case PT_DYNAMIC:
			if (o->dynamic || p.p_filesz < sizeof(elf_dyn) || p.p_filesz % sizeof(elf_dyn))
				return LinkerError::invalidProgramHeader;
			dynamicBytes = p.p_filesz;
			o->dynamic = static_cast<elf_dyn *>(load(p.p_vaddr, dynamicBytes, PF_R, alignof(elf_dyn)));
			break;
		case PT_TLS:
			if (o->tlsAlignment || p.p_filesz > p.p_memsz || (p.p_align & (p.p_align - 1)))
				return LinkerError::invalidProgramHeader;
			o->tlsAlignment = p.p_align ? p.p_align : 1;
			o->tlsSegmentSize = p.p_memsz;
			o->tlsImageSize = p.p_filesz;
			o->tlsImagePtr = load(p.p_vaddr, p.p_filesz, PF_R, 1);
			if (p.p_filesz && !o->tlsImagePtr)
				return LinkerError::invalidProgramHeader;
			break;
		case PT_GNU_RELRO: {
			constexpr size_t pageSize = 4096;
			size_t floor = p.p_vaddr & ~(pageSize - 1), end;
			if (o->relroSize || !p.p_memsz || __builtin_add_overflow(p.p_vaddr, p.p_memsz, &end)
					|| end > SIZE_MAX - (pageSize - 1))
				return LinkerError::invalidProgramHeader;
			// The kernel validates the rounded bounds against the admitted PT_LOAD.
			o->relroBase = o->baseAddress + floor;
			o->relroSize = alignUp(end, pageSize) - floor;
			break;
		}
		}
	}
	if (!o->dynamic)
		return LinkerError::invalidProgramHeader;

	size_t strings = 0, stringBytes = 0, symbols = 0, sysvHash = 0, gnuHash = 0;
	size_t rela = 0, relaBytes = 0, jump = 0, jumpBytes = 0;
	size_t init = 0, initBytes = 0, fini = 0, finiBytes = 0;
	size_t preinit = 0, preinitBytes = 0, i = 0;
	for (; i < dynamicBytes / sizeof(elf_dyn); ++i) {
		const auto &d = o->dynamic[i];
		auto value = d.d_un.d_val;
		if (d.d_tag == DT_NULL)
			break;
		switch (d.d_tag) {
		case DT_HASH: sysvHash = value; break;
		case DT_GNU_HASH: gnuHash = value; break;
		case DT_STRTAB: strings = value; break;
		case DT_STRSZ: stringBytes = value; break;
		case DT_SYMTAB: symbols = value; break;
		case DT_SYMENT:
			if (value != sizeof(elf_sym))
				return LinkerError::invalidProgramHeader;
			break;
		case DT_RELA: rela = value; break;
		case DT_RELASZ: relaBytes = value; break;
		case DT_RELAENT:
			if (value != sizeof(elf_rela))
				return LinkerError::invalidProgramHeader;
			break;
		case DT_JMPREL: jump = value; break;
		case DT_PLTRELSZ: jumpBytes = value; break;
		case DT_PLTREL:
			if (value != DT_RELA)
				return unsupported("DT_PLTREL value", value, true);
			break;
		case DT_INIT_ARRAY: init = value; break;
		case DT_INIT_ARRAYSZ: initBytes = value; break;
		case DT_FINI_ARRAY: fini = value; break;
		case DT_FINI_ARRAYSZ: finiBytes = value; break;
		case DT_PREINIT_ARRAY: preinit = value; break;
		case DT_PREINIT_ARRAYSZ: preinitBytes = value; break;
		case DT_INIT:
		case DT_FINI:
			if (value && !load(value, 1, PF_X, 1))
				return LinkerError::invalidProgramHeader;
			break;
		case DT_PLTGOT:
			if (!load(value, sizeof(void *) * 3, PF_R | PF_W, alignof(void *)))
				return LinkerError::invalidProgramHeader;
			break;
		case DT_FLAGS:
			if (value & ~(DF_ORIGIN | DF_BIND_NOW | DF_STATIC_TLS))
				return unsupported("DT_FLAGS bits", value & ~(DF_ORIGIN | DF_BIND_NOW | DF_STATIC_TLS), true);
			if ((value & DF_STATIC_TLS) && o->objectRts != 1)
				return unsupported("runtime DF_STATIC_TLS");
			break;
		case DT_FLAGS_1:
			if (value & ~(DF_1_ORIGIN | DF_1_NOW | DF_1_PIE | DF_1_NODELETE))
				return unsupported("DT_FLAGS_1 bits", value & ~(DF_1_ORIGIN | DF_1_NOW | DF_1_PIE | DF_1_NODELETE), true);
			o->noDelete = value & DF_1_NODELETE;
			break;
		case DT_NEEDED: case DT_RUNPATH: case DT_SONAME:
		case DT_BIND_NOW: case DT_RELACOUNT: case DT_DEBUG:
			break;
		default:
			return unsupported("dynamic tag", d.d_tag, true);
		}
	}
	if (i == dynamicBytes / sizeof(elf_dyn))
		return LinkerError::invalidProgramHeader;
	o->dynamicCount = i;

	auto names = static_cast<const char *>(load(strings, stringBytes, PF_R, 1));
	size_t symbolRoom = o->loadBytes(symbols, PF_R);
	if (!strings || !stringBytes || !names || names[stringBytes - 1] || !symbols
			|| !load(symbols, sizeof(elf_sym), PF_R, alignof(elf_sym)))
		return LinkerError::invalidProgramHeader;
	if (strings >= symbols && strings - symbols < symbolRoom)
		symbolRoom = strings - symbols;
	size_t maxSymbols = symbolRoom / sizeof(elf_sym);
	frg::optional<size_t> count;
	if (sysvHash) {
		count = validateSymbolHash(o, sysvHash, false, maxSymbols);
		if (!count)
			return LinkerError::invalidProgramHeader;
	}
	if (gnuHash) {
		auto gnuCount = validateSymbolHash(o, gnuHash, true, count ? *count : maxSymbols);
		if (!gnuCount)
			return LinkerError::invalidProgramHeader;
		if (!count)
			count = gnuCount;
	}
	if (!count || !*count)
		return LinkerError::invalidProgramHeader;
	o->symbolCount = *count;
	auto syms = static_cast<const elf_sym *>(load(symbols, *count * sizeof(elf_sym), PF_R,
			alignof(elf_sym)));
	for (size_t index = 0; index < *count; ++index) {
		if (syms[index].st_name >= stringBytes)
			return LinkerError::invalidProgramHeader;
		if (ELF_ST_BIND(syms[index].st_info) == STB_GNU_UNIQUE)
			return unsupported("STB_GNU_UNIQUE");
		if (ELF_ST_TYPE(syms[index].st_info) == STT_GNU_IFUNC)
			return unsupported("STT_GNU_IFUNC");
	}
	for (i = 0; i < o->dynamicCount; ++i) {
		const auto &d = o->dynamic[i];
		if (d.d_tag != DT_NEEDED && d.d_tag != DT_RUNPATH && d.d_tag != DT_SONAME)
			continue;
		auto value = d.d_un.d_val;
		if (value >= stringBytes || !names[value])
			return LinkerError::invalidProgramHeader;
		if (d.d_tag == DT_RUNPATH && !validRunpath(names + value))
			return unsupported("DT_RUNPATH component");
	}

	for (auto [offset, bytes] : {frg::tuple{rela, relaBytes}, frg::tuple{jump, jumpBytes}}) {
		if (!bytes)
			continue;
		auto table = static_cast<const elf_rela *>(load(offset, bytes, PF_R, alignof(elf_rela)));
		if (!table || bytes % sizeof(elf_rela))
			return LinkerError::invalidProgramHeader;
		for (size_t j = 0; j < bytes / sizeof(elf_rela); ++j) {
			const auto &r = table[j];
			auto symbol = ELF_R_SYM(r.r_info);
			auto type = ELF_R_TYPE(r.r_info);
			if (type == R_NONE)
				continue;
			if (!load(r.r_offset, sizeof(uint64_t), PF_W, 1) || symbol >= *count)
				return LinkerError::invalidProgramHeader;
			switch (type) {
			case R_RELATIVE:
				if (symbol)
					return LinkerError::invalidProgramHeader;
				break;
			case R_ABSOLUTE: case R_GLOB_DAT:
				if (!symbol)
					return LinkerError::invalidProgramHeader;
				[[fallthrough]];
			case R_JUMP_SLOT:
				if (symbol && ELF_ST_TYPE(syms[symbol].st_info) == STT_TLS)
					return LinkerError::invalidProgramHeader;
				break;
			case R_TLS_DTPMOD: case R_TLS_DTPREL: case R_TLS_TPREL:
				if (symbol && ELF_ST_TYPE(syms[symbol].st_info) != STT_TLS)
					return LinkerError::invalidProgramHeader;
				if (type == R_TLS_DTPMOD && r.r_addend)
					return unsupported("R_X86_64_DTPMOD64 addend");
				if (type == R_TLS_TPREL && o->objectRts != 1)
					return unsupported("runtime R_X86_64_TPOFF64");
				break;
			default:
				return unsupported("relocation type", type, true);
			}
		}
	}
	for (auto [array, bytes] : {frg::tuple{init, initBytes}, frg::tuple{fini, finiBytes},
				frg::tuple{preinit, preinitBytes}})
		if (bytes && (bytes % sizeof(InitFuncPtr) || !load(array, bytes, PF_R, alignof(InitFuncPtr))))
			return LinkerError::invalidProgramHeader;

	_parseDynamic(o);
	if (gnuHash) {
		o->hashStyle = HashStyle::gnu;
		o->hashTableOffset = gnuHash;
	}
	return frg::success;
}
#endif

void ObjectRepository::_parseDynamic(SharedObject *object) {
	if(!object->dynamic)
		mlibc::infoLogger() << "ldso: Object '" << object->name
				<< "' does not have a dynamic section" << frg::endlog;
	__ensure(object->dynamic);

	// Fix up these offsets to addresses after the loop, since the
	// addresses depend on the value of DT_STRTAB.
	frg::optional<ptrdiff_t> runpath_offset;
	/* If true, ignore the RPATH.  */
	bool runpath_found = false;
	frg::optional<ptrdiff_t> soname_offset;

	for(size_t i = 0; object->dynamic[i].d_tag != DT_NULL; i++) {
		elf_dyn *dynamic = &object->dynamic[i];
		switch(dynamic->d_tag) {
		// handle hash table, symbol table and string table
		case DT_HASH:
			object->hashStyle = HashStyle::systemV;
			object->hashTableOffset = dynamic->d_un.d_ptr;
			break;
		case DT_GNU_HASH:
			object->hashStyle = HashStyle::gnu;
			object->hashTableOffset = dynamic->d_un.d_ptr;
			break;
		case DT_STRTAB:
			object->stringTableOffset = dynamic->d_un.d_ptr;
			break;
		case DT_STRSZ:
			break; // we don't need the size of the string table
		case DT_SYMTAB:
			object->symbolTableOffset = dynamic->d_un.d_ptr;
			break;
		case DT_SYMENT:
			__ensure(dynamic->d_un.d_val == sizeof(elf_sym));
			break;
		// handle lazy relocation table
		case DT_PLTGOT:
			object->globalOffsetTable = (void **)(object->baseAddress
					+ dynamic->d_un.d_ptr);
			break;
		case DT_JMPREL:
			object->lazyRelocTableOffset = dynamic->d_un.d_ptr;
			break;
		case DT_PLTRELSZ:
			object->lazyTableSize = dynamic->d_un.d_val;
			break;
		case DT_PLTREL:
			if(dynamic->d_un.d_val == DT_RELA) {
				object->lazyExplicitAddend = true;
			}else{
				__ensure(dynamic->d_un.d_val == DT_REL);
				object->lazyExplicitAddend = false;
			}
			break;
		// TODO: Implement this correctly!
		case DT_SYMBOLIC:
			object->symbolicResolution = true;
			break;
		case DT_BIND_NOW:
			object->eagerBinding = true;
			break;
		case DT_FLAGS: {
			if(dynamic->d_un.d_val & DF_SYMBOLIC)
				object->symbolicResolution = true;
			if(dynamic->d_un.d_val & DF_STATIC_TLS)
				object->haveStaticTls = true;
			if(dynamic->d_un.d_val & DF_BIND_NOW)
				object->eagerBinding = true;

			auto ignored = DF_BIND_NOW | DF_SYMBOLIC | DF_STATIC_TLS;
#ifdef __riscv
			// Work around https://sourceware.org/bugzilla/show_bug.cgi?id=24673.
			ignored |= DF_TEXTREL;
#else
			if(dynamic->d_un.d_val & DF_TEXTREL)
				mlibc::panicLogger() << "\e[31mrtld: DF_TEXTREL is unimplemented" << frg::endlog;
#endif
			if(dynamic->d_un.d_val & ~ignored)
				mlibc::infoLogger() << "\e[31mrtld: DT_FLAGS(" << frg::hex_fmt{dynamic->d_un.d_val & ~ignored}
						<< ") is not implemented correctly!\e[39m"
						<< frg::endlog;
		} break;
		case DT_FLAGS_1:
			if(dynamic->d_un.d_val & DF_1_NOW)
				object->eagerBinding = true;
			// The DF_1_PIE flag is informational only. It is used by e.g file(1).
			// The DF_1_NODELETE flag has a similar effect to RTLD_NODELETE, both of which we
			// ignore because we don't implement dlclose().
			if(dynamic->d_un.d_val & ~(DF_1_NOW | DF_1_PIE | DF_1_NODELETE))
				mlibc::infoLogger() << "\e[31mrtld: DT_FLAGS_1(" << frg::hex_fmt{dynamic->d_un.d_val}
						<< ") is not implemented correctly!\e[39m"
						<< frg::endlog;
			break;
		case DT_RPATH:
			if (runpath_found) {
				/* Ignore RPATH if RUNPATH was present.  */
				break;
			}
			[[fallthrough]];
		case DT_RUNPATH:
			runpath_found = dynamic->d_tag == DT_RUNPATH;
			runpath_offset = dynamic->d_un.d_val;
			break;
		case DT_INIT:
			if(dynamic->d_un.d_ptr != 0)
				object->initPtr = (InitFuncPtr)(object->baseAddress + dynamic->d_un.d_ptr);
			break;
		case DT_FINI:
			if(dynamic->d_un.d_ptr != 0)
				object->finiPtr = (InitFuncPtr)(object->baseAddress + dynamic->d_un.d_ptr);
			break;
		case DT_INIT_ARRAY:
			if(dynamic->d_un.d_ptr != 0)
				object->initArray = (InitFuncPtr *)(object->baseAddress + dynamic->d_un.d_ptr);
			break;
		case DT_FINI_ARRAY:
			if(dynamic->d_un.d_ptr != 0)
				object->finiArray = (InitFuncPtr *)(object->baseAddress + dynamic->d_un.d_ptr);
			break;
		case DT_INIT_ARRAYSZ:
			object->initArraySize = dynamic->d_un.d_val;
			break;
		case DT_FINI_ARRAYSZ:
			object->finiArraySize = dynamic->d_un.d_val;
			break;
		case DT_PREINIT_ARRAY:
			if(dynamic->d_un.d_ptr != 0) {
				// Only the main object is allowed pre-initializers.
				__ensure(object->isMainObject);
				object->preInitArray = (InitFuncPtr *)(object->baseAddress + dynamic->d_un.d_ptr);
			}
			break;
		case DT_PREINIT_ARRAYSZ:
			// Only the main object is allowed pre-initializers.
			__ensure(object->isMainObject);
			object->preInitArraySize = dynamic->d_un.d_val;
			break;
		case DT_DEBUG:
#if ELF_CLASS == ELFCLASS32
			dynamic->d_un.d_val = reinterpret_cast<Elf32_Word>(&globalDebugInterface);
#elif ELF_CLASS == ELFCLASS64
			dynamic->d_un.d_val = reinterpret_cast<Elf64_Xword>(&globalDebugInterface);
#endif
			break;
		case DT_SONAME:
			soname_offset = dynamic->d_un.d_val;
			break;
		// handle version information
		case DT_VERSYM:
			object->versionTableOffset = dynamic->d_un.d_ptr;
			break;
		case DT_VERDEF:
			object->versionDefinitionTableOffset = dynamic->d_un.d_ptr;
			break;
		case DT_VERDEFNUM:
			object->versionDefinitionCount = dynamic->d_un.d_val;
			break;
		case DT_VERNEED:
			object->versionRequirementTableOffset = dynamic->d_un.d_ptr;
			break;
		case DT_VERNEEDNUM:
			object->versionRequirementCount = dynamic->d_un.d_val;
			break;
		// ignore unimportant tags
		case DT_NEEDED: // we handle this later
		case DT_RELA: case DT_RELASZ: case DT_RELAENT: case DT_RELACOUNT:
		case DT_REL: case DT_RELSZ: case DT_RELENT: case DT_RELCOUNT:
		case DT_RELR: case DT_RELRSZ: case DT_RELRENT:
#ifdef __riscv
		case DT_TEXTREL: // Work around https://sourceware.org/bugzilla/show_bug.cgi?id=24673.
#endif
			break;
		case DT_TLSDESC_PLT: case DT_TLSDESC_GOT:
			break;
		default:
			// Ignore unknown entries in the os-specific area as we don't use them.
			if((dynamic->d_tag < DT_LOOS || dynamic->d_tag > DT_HIOS)
			&& (dynamic->d_tag < DT_LOPROC || dynamic->d_tag > DT_HIPROC)) {
				mlibc::panicLogger() << "Unexpected dynamic entry "
					<< (void *)dynamic->d_tag << " in object" << frg::endlog;
			}
		}
	}

	if(runpath_offset) {
		object->runPath = reinterpret_cast<const char *>(object->baseAddress
				+ object->stringTableOffset + *runpath_offset);
	}
	if(soname_offset) {
		object->soName = reinterpret_cast<const char *>(object->baseAddress
				+ object->stringTableOffset + *soname_offset);
	}
}

void ObjectRepository::_parseVerdef(SharedObject *object) {
	if(!object->versionDefinitionTableOffset) {
		if(rtldConfig.debugVerbose)
			mlibc::infoLogger()
				<< "mlibc: Object " << object->name
				<< " defines no versions" << frg::endlog;
		return;
	}

	if(rtldConfig.debugVerbose)
		mlibc::infoLogger()
			<< "mlibc: Object " << object->name
			<< " defines " << object->versionDefinitionCount
			<< " version(s)" << frg::endlog;

	uintptr_t address =
		object->baseAddress
		+ object->versionDefinitionTableOffset;

	for(size_t i = 0; i < object->versionDefinitionCount; i++) {
		elf_verdef def;
		memcpy(&def, reinterpret_cast<void *>(address), sizeof(elf_verdef));

		// Required by spec.
		__ensure(def.vd_version == 1);
		__ensure(def.vd_cnt >= 1);
		__ensure(!(def.vd_flags & ~(VER_FLG_BASE | VER_FLG_WEAK)));

		// NOTE(qookie): glibc also ignores any additional Verdaux entries after the
		// first one.
		elf_verdaux aux;
		memcpy(&aux, reinterpret_cast<void *>(address + def.vd_aux), sizeof(elf_verdaux));

		const char *name =
			reinterpret_cast<const char *>(
				object->baseAddress
				+ object->stringTableOffset + aux.vda_name);

		if(rtldConfig.debugVerbose)
			mlibc::infoLogger()
				<< "mlibc: Object " << object->name
				<< " defines version " << name
				<< " (index " << def.vd_ndx << ")"
				<< frg::endlog;

		if(!(def.vd_flags & VER_FLG_BASE)) {
			SymbolVersion ver{name, def.vd_hash};
			object->definedVersions.push(ver);
			object->knownVersions.insert(def.vd_ndx, ver);
		}

		address += def.vd_next;
	}
}

void ObjectRepository::_parseVerneed(SharedObject *object) {
	if(!object->versionRequirementTableOffset) {
		if(rtldConfig.debugVerbose)
			mlibc::infoLogger() << "mlibc: Object " << object->name << " requires no versions" << frg::endlog;
		return;
	}

	if(rtldConfig.debugVerbose)
		mlibc::infoLogger()
			<< "mlibc: Object " << object->name
			<< " requires " << object->versionRequirementCount
			<< " version(s)" << frg::endlog;

	uintptr_t address =
		object->baseAddress
		+ object->versionRequirementTableOffset;

	for(size_t i = 0; i < object->versionRequirementCount; i++) {
		elf_verneed need;
		memcpy(&need, reinterpret_cast<void *>(address), sizeof(elf_verneed));

		// Required by spec.
		__ensure(need.vn_version == 1);

		frg::string_view file =
			reinterpret_cast<const char *>(
				object->baseAddress
				+ object->stringTableOffset + need.vn_file);

		// Figure out the target object from file
		SharedObject *target = nullptr;
		for(auto dep : object->dependencies) {
			if(rtldConfig.debugVerbose)
				mlibc::infoLogger()
					<< "mlibc: Trying " << dep->name << " (SONAME: "
					<< dep->soName << ") to satisfy " << file << frg::endlog;
			if(dep->name == file || (dep->soName && dep->soName == file)) {
				target = dep;
				break;
			}
		}
		if(!target)
			mlibc::panicLogger()
				<< "mlibc: No object named \""
				<< file
				<< "\" found for VERNEED entry of object "
				<< object->name << frg::endlog;

		if(rtldConfig.debugVerbose)
			mlibc::infoLogger()
				<< "mlibc: Object " << object->name
				<< " requires " << need.vn_cnt
				<< " version(s) from DSO "
				<< file << frg::endlog;

		uintptr_t auxAddr = address + need.vn_aux;
		for(size_t j = 0; j < need.vn_cnt; j++) {
			elf_vernaux aux;
			memcpy(&aux, reinterpret_cast<void *>(auxAddr), sizeof(elf_vernaux));

			// TODO(qookie): Handle weak versions.
			__ensure(!aux.vna_flags);

			const char *name =
				reinterpret_cast<const char *>(
					object->baseAddress
					+ object->stringTableOffset + aux.vna_name);

			if(rtldConfig.debugVerbose)
				mlibc::infoLogger()
					<< "mlibc:   Object " << object->name
					<< " requires version " << name
					<< " (index " << aux.vna_other
					<< ") from DSO " << file
					<< frg::endlog;

			frg::optional<SymbolVersion> ver;
			for(auto &def : target->definedVersions) {
				if(def.hash() != aux.vna_hash) continue;
				if(def.name() == name) {
					ver = def;
					break;
				}
			}

			if(!ver)
				mlibc::panicLogger()
					<< "mlibc: Object " << target->name
					<< " does not define version \""
					<< name << "\" needed by object "
					<< object->name << frg::endlog;

			bool isDefault = !(aux.vna_other & 0x8000);
			// Bit 15 indicates whether the static linker should ignore this version.
			object->knownVersions.insert(aux.vna_other & 0x7FFF, isDefault ? ver->makeDefault() : *ver);

			auxAddr += aux.vna_next;
		}
		address += need.vn_next;
	}
}

frg::expected<LinkerError, void> ObjectRepository::_discoverDependencies(SharedObject *object,
		Scope *localScope, uint64_t rts) {
	if(object->isMainObject) {
		for(auto preload : *preloads) {
			frg::expected<LinkerError, SharedObject *> libraryResult;
			if (preload.find_first('/') == size_t(-1)) {
				libraryResult = requestObjectWithName(preload, object, globalScope.get(), false, 1);
			} else {
				libraryResult = requestObjectAtPath(preload, globalScope.get(), false, 1);
			}
			if(!libraryResult)
				mlibc::panicLogger() << "rtld: Could not load preload " << preload << frg::endlog;

			if(rtldConfig.debugVerbose)
				mlibc::infoLogger() << "rtld: Preloading " << preload << frg::endlog;

			auto library = libraryResult.value();
			object->dependencies.push_back(library);
			if (library->wasVisited)
				continue;
			library->wasVisited = true;
			dependencyQueue.push_back(library);
		}
	}

	// Load required dynamic libraries.
	for(size_t i = 0; object->dynamic[i].d_tag != DT_NULL; i++) {
		elf_dyn *dynamic = &object->dynamic[i];
		if(dynamic->d_tag != DT_NEEDED)
			continue;

		const char *library_str = (const char *)(object->baseAddress
				+ object->stringTableOffset + dynamic->d_un.d_val);

		frg::string_view name{library_str};
#ifdef MLIBC_GULTALL_SHARED_RTLD
		if (name.find_first('/') != size_t(-1) && !name.starts_with("/")) {
			clearDiagnostic();
			unsupportedMetadata = {"relative DT_NEEDED pathname"};
			recordFailedPath(object->path);
			return LinkerError::unsupportedMetadata;
		}
		auto libraryResult = name.starts_with("/")
			? requestObjectAtPath(name, localScope, false, rts)
			: requestObjectWithName(name, object, localScope, false, rts);
#else
		auto libraryResult = requestObjectWithName(name, object, localScope, false, rts);
#endif
		if (!libraryResult)
			return libraryResult.error();

		auto library = libraryResult.value();
		if (!object->dependencies.try_reserve(object->dependencies.size() + 1)) {
#ifdef MLIBC_GULTALL_SHARED_RTLD
			recordFailedPath(library->path);
#endif
			return LinkerError::outOfMemory;
		}
		object->dependencies.push(library);
		if (library->wasVisited)
			continue;
		if (!dependencyQueue.try_reserve(dependencyQueue.size() + 1)) {
#ifdef MLIBC_GULTALL_SHARED_RTLD
			recordFailedPath(library->path);
#endif
			return LinkerError::outOfMemory;
		}
		library->wasVisited = true;
		dependencyQueue.push_back(library);
	}
	return frg::success;
}

void ObjectRepository::_addLoadedObject(SharedObject *object) {
#ifndef MLIBC_GULTALL_SHARED_RTLD
	_nameMap.insert(object->name, object);
#endif
	loadedObjects.push_back(object);
}

// --------------------------------------------------------
// SharedObject
// --------------------------------------------------------

SharedObject::SharedObject(bool is_main_object, Scope *local_scope, uint64_t object_rts)
		: name(getAllocator()), path(getAllocator()),
		interpreterPath(getAllocator()), soName(nullptr),
		isMainObject(is_main_object), objectRts(object_rts), inLinkMap(false),
		baseAddress(0), localScope(local_scope), dynamic(nullptr),
		globalOffsetTable(nullptr), entry(nullptr), tlsSegmentSize(0),
		tlsAlignment(0), tlsImageSize(0), tlsImagePtr(nullptr),
		tlsInitialized(false), hashTableOffset(0), symbolTableOffset(0),
		stringTableOffset(0),
		knownVersions({}, getAllocator()), definedVersions(getAllocator()),
		lazyRelocTableOffset(0), lazyTableSize(0),
		lazyExplicitAddend(false), symbolicResolution(false),
		eagerBinding(false), haveStaticTls(false),
		dependencies(getAllocator()), tlsModel(TlsModel::null),
		tlsOffset(0), globalRts(0), wasLinked(false),
		scheduledForInit(false), onInitStack(false),
		wasInitialized(false) { }

SharedObject::SharedObject(const char *name, frg::string<MemoryAllocator> path,
	bool is_main_object, Scope *local_scope, uint64_t object_rts)
		: SharedObject(is_main_object, local_scope, object_rts) {
	this->name = frg::string<MemoryAllocator>{name, getAllocator()};
	this->path = std::move(path);
}

SharedObject::SharedObject(const char *name, const char *path,
	bool is_main_object, Scope *localScope, uint64_t object_rts)
		: SharedObject(name,
			frg::string<MemoryAllocator> { path, getAllocator() },
			is_main_object, localScope, object_rts) {}

frg::tuple<ObjectSymbol, SymbolVersion> SharedObject::getSymbolByIndex(size_t index) {
	SymbolVersion ver{1}; // If we don't have any version information, treat all symbols as global.
	ObjectSymbol sym{
		this,
		reinterpret_cast<elf_sym *>(
			baseAddress
			+ symbolTableOffset
			+ index * sizeof(elf_sym))};

	if(versionTableOffset) {
		// Pull out the VERSYM entry for this symbol
		elf_version verIdx;
		memcpy(
			&verIdx,
			reinterpret_cast<void *>(
				baseAddress
				+ versionTableOffset
				+ index * sizeof(elf_version)),
			sizeof(elf_version)
		);

		// Bit 15 indicates that this version is not the default one.
		bool isDefault = !(verIdx & 0x8000);
		verIdx &= 0x7FFF;

		// 0 and 1 are special, 0 is local, 1 is global (not in VERDEF/VERNEED)
		if(verIdx != 0 && verIdx != 1) {
			auto maybeVer = knownVersions.find(verIdx);
			if(maybeVer == knownVersions.end())
				mlibc::panicLogger()
					<< "mlibc: Symbol " << sym.getString()
					<< " of object " << name
					<< " has invalid version index " << verIdx
					<< frg::endlog;

			ver = maybeVer->get<1>();
		} else {
			ver = SymbolVersion{verIdx};
		}

		if(isDefault)
			ver = ver.makeDefault();

		if(rtldConfig.debugVerbose)
			mlibc::infoLogger()
				<< "mlibc: Symbol " << sym.getString()
				<< " of object " << name
				<< " has version " << ver.name()
				<< " and " << (ver.isDefault() ? "is" : "isn't")
				<< " the default version"
				<< frg::endlog;
	} else {
		// If we have no version information, the only symbol we've got is the default.
		ver = ver.makeDefault();
	}

	return {sym, ver};
}

void processLateRelocation(Relocation rel) {
	// resolve the symbol if there is a symbol
	frg::optional<ObjectSymbol> p;
	if(rel.symbol_index()) {
		auto [sym, ver] = rel.object()->getSymbolByIndex(rel.symbol_index());

		p = Scope::resolveGlobalOrLocal(*globalScope, rel.object()->localScope,
				sym.getString(), rel.object()->objectRts, Scope::resolveCopy, ver);
	}

	switch(rel.type()) {
	case R_COPY:
		__ensure(p);
		memcpy(rel.destination(), (void *)p->virtualAddress(), p->symbol()->st_size);
		break;

	case R_IRELATIVE:
		rel.relocate(handleIfunc(rel.object()->baseAddress + rel.addend_rel()));
		break;

	default:
		break;
	}
}

void processLateRelocations(SharedObject *object) {
	frg::optional<uintptr_t> rel_offset;
	frg::optional<size_t> rel_length;

	frg::optional<uintptr_t> rela_offset;
	frg::optional<size_t> rela_length;

	for(size_t i = 0; object->dynamic[i].d_tag != DT_NULL; i++) {
		elf_dyn *dynamic = &object->dynamic[i];

		switch(dynamic->d_tag) {
		case DT_REL:
			rel_offset = dynamic->d_un.d_ptr;
			break;
		case DT_RELSZ:
			rel_length = dynamic->d_un.d_val;
			break;
		case DT_RELENT:
			__ensure(dynamic->d_un.d_val == sizeof(elf_rel));
			break;
		case DT_RELA:
			rela_offset = dynamic->d_un.d_ptr;
			break;
		case DT_RELASZ:
			rela_length = dynamic->d_un.d_val;
			break;
		case DT_RELAENT:
			__ensure(dynamic->d_un.d_val == sizeof(elf_rela));
			break;
		}
	}

	if(rela_offset && rela_length) {
		for(size_t offset = 0; offset < *rela_length; offset += sizeof(elf_rela)) {
			auto reloc = (elf_rela *)(object->baseAddress + *rela_offset + offset);
			auto r = Relocation(object, reloc);
			processLateRelocation(r);
		}
	} else if(rel_offset && rel_length) {
		for(size_t offset = 0; offset < *rel_length; offset += sizeof(elf_rel)) {
			auto reloc = (elf_rel *)(object->baseAddress + *rel_offset + offset);
			auto r = Relocation(object, reloc);
			processLateRelocation(r);
		}
	}else{
		__ensure(!rela_offset && !rela_length);
		__ensure(!rel_offset && !rel_length);
	}
}

void doInitialize(SharedObject *object) {
	__ensure(object->wasLinked);
	__ensure(!object->wasInitialized);

	if(rtldConfig.debugVerbose)
		mlibc::infoLogger() << "rtld: Initialize " << object->name << frg::endlog;

	if(rtldConfig.debugVerbose)
		mlibc::infoLogger() << "rtld: Running DT_INIT function" << frg::endlog;
	if(object->initPtr != nullptr)
		object->initPtr();

	if(rtldConfig.debugVerbose)
		mlibc::infoLogger() << "rtld: Running DT_INIT_ARRAY functions" << frg::endlog;
	__ensure((object->initArraySize % sizeof(InitFuncPtr)) == 0);
	for(size_t i = 0; i < object->initArraySize / sizeof(InitFuncPtr); i++)
		object->initArray[i]();

	if(rtldConfig.debugVerbose)
		mlibc::infoLogger() << "rtld: Object initialization complete" << frg::endlog;
	object->wasInitialized = true;
}

void doDestruct(SharedObject *object) {
	if(!object->wasInitialized || object->wasDestroyed)
		return;

	if(rtldConfig.debugVerbose)
		mlibc::infoLogger() << "rtld: Destruct " << object->name << frg::endlog;

	if(rtldConfig.debugVerbose)
		mlibc::infoLogger() << "rtld: Running DT_FINI_ARRAY functions" << frg::endlog;
	__ensure((object->finiArraySize % sizeof(InitFuncPtr)) == 0);
	for(size_t i = object->finiArraySize / sizeof(InitFuncPtr); i > 0; i--)
		object->finiArray[i - 1]();

	if(rtldConfig.debugVerbose)
		mlibc::infoLogger() << "rtld: Running DT_FINI function" << frg::endlog;
	if(object->finiPtr != nullptr)
		object->finiPtr();

	if(rtldConfig.debugVerbose)
		mlibc::infoLogger() << "rtld: Object destruction complete" << frg::endlog;
	object->wasDestroyed = true;
}

// --------------------------------------------------------
// RuntimeTlsMap
// --------------------------------------------------------

RuntimeTlsMap::RuntimeTlsMap()
: initialPtr{0}, initialLimit{0}, indices{getAllocator()}, tcbs{getAllocator()} { }

void initTlsObjects(Tcb *tcb, const frg::vector<SharedObject *, MemoryAllocator> &objects, bool checkInitialized) {
	// Initialize TLS segments that follow the static model.
	for(auto object : objects) {
		if(object->tlsModel == TlsModel::initial) {
			if(checkInitialized && object->tlsInitialized)
				continue;

			char *tcb_ptr = reinterpret_cast<char *>(tcb);
			auto tls_ptr = tcb_ptr + object->tlsOffset;

			if constexpr (tlsAboveTp) {
				tls_ptr += sizeof(Tcb);
			}

			memset(tls_ptr, 0, object->tlsSegmentSize);
			memcpy(tls_ptr, object->tlsImagePtr, object->tlsImageSize);

			if (rtldConfig.debugVerbose) {
				mlibc::infoLogger() << "rtld: wrote tls image at " << (void *)tls_ptr
						<< ", size = 0x" << frg::hex_fmt{object->tlsSegmentSize} << frg::endlog;
			}

			if (checkInitialized)
				object->tlsInitialized = true;
		}
	}
}

#ifdef MLIBC_GULTALL_SHARED_RTLD
namespace {
struct TlsCacheEntry {
	uint64_t id;
	void *pointer;
};
struct RtldThreadState {
	frg::vector<TlsCacheEntry, MemoryAllocator> cache{getAllocator()};
	frg::vector<TlsCacheEntry, MemoryAllocator> staged{getAllocator()};
	frg::vector<TlsCacheEntry, MemoryAllocator> pendingCache{getAllocator()};
	void **pendingPointers = nullptr;
	uint64_t revision = 0;
};

// Every slot mutation is protected by runtimeTlsMapLock. Only retirement
// invalidates pointers in other threads' caches.
uint64_t tlsRetirementRevision = 1;

void *allocateTlsBlock(SharedObject *object) {
	auto block = getAllocator().allocate_aligned(object->tlsAlignment, object->tlsSegmentSize);
	if (!block)
		return nullptr;
	memset(block, 0, object->tlsSegmentSize);
	if (object->tlsImageSize)
		memcpy(block, object->tlsImagePtr, object->tlsImageSize);
	return block;
}

bool prepareThreadSlots(Tcb *tcb, size_t count) {
	auto state = static_cast<RtldThreadState *>(tcb->rtldThreadState);
	if (state->cache.size() < count && state->staged.size() < count
			&& !state->staged.try_resize(count, TlsCacheEntry{}))
		return false;
	if (tcb->dtvSize >= count)
		return true;
	size_t bytes;
	if (__builtin_mul_overflow(count, sizeof(void *), &bytes))
		return false;
	auto pointers = static_cast<void **>(getAllocator().allocate(bytes));
	if (!pointers)
		return false;
	memset(pointers, 0, bytes);
	if (tcb->dtvSize)
		memcpy(pointers, tcb->dtvPointers, tcb->dtvSize * sizeof(void *));
	if (tcb->dtvPointers)
		getAllocator().free(tcb->dtvPointers);
	tcb->dtvPointers = pointers;
	tcb->dtvSize = count;
	return true;
}

void freeThreadSlots(Tcb *tcb) {
	for (size_t i = 1; i < tcb->dtvSize; ++i) {
		auto object = runtimeTlsMap->indices[i];
		if (object && object->tlsModel == TlsModel::dynamic && tcb->dtvPointers[i])
			getAllocator().free(tcb->dtvPointers[i]);
	}
	if (tcb->dtvPointers)
		getAllocator().free(tcb->dtvPointers);
	frg::destruct(getAllocator(), static_cast<RtldThreadState *>(tcb->rtldThreadState));
	tcb->rtldThreadState = nullptr;
	tcb->dtvPointers = nullptr;
	tcb->dtvSize = 0;
}

bool registerThreadSlots(Tcb *tcb) {
	auto allocation = getAllocator().allocate(sizeof(RtldThreadState));
	if (!allocation)
		return false;
	tcb->rtldThreadState = new (allocation) RtldThreadState{};
	tcb->dtvPointers = nullptr;
	tcb->dtvSize = 0;
	if (!runtimeTlsMap->tcbs.try_reserve(runtimeTlsMap->tcbs.size() + 1)
			|| !prepareThreadSlots(tcb, runtimeTlsMap->indices.size())) {
		freeThreadSlots(tcb);
		return false;
	}

	for (size_t i = 1; i < runtimeTlsMap->indices.size(); ++i) {
		auto object = runtimeTlsMap->indices[i];
		if (!object || !object->tlsPublished)
			continue;
		if (object->tlsModel == TlsModel::initial) {
			auto pointer = reinterpret_cast<char *>(tcb) + object->tlsOffset;
			tcb->dtvPointers[i] = pointer;
			if (object->tlsImageSize)
				memcpy(pointer, object->tlsImagePtr, object->tlsImageSize);
		} else {
			tcb->dtvPointers[i] = allocateTlsBlock(object);
			if (!tcb->dtvPointers[i]) {
				freeThreadSlots(tcb);
				return false;
			}
		}
	}
	runtimeTlsMap->tcbs.push(tcb);
	return true;
}

void *tlsAddressLocked(Tcb *tcb, uint64_t id) {
	size_t slot = static_cast<uint32_t>(id);
	if (!slot || slot >= runtimeTlsMap->indices.size() || slot >= tcb->dtvSize)
		return nullptr;
	auto object = runtimeTlsMap->indices[slot];
	if (!object || !object->tlsPublished || object->tlsId() != id)
		return nullptr;
	return tcb->dtvPointers[slot];
}
} // namespace
void *gultallTlsAddress(uint64_t id) {
	auto tcb = mlibc::get_current_tcb();
	if (!tcb || !tcb->rtldThreadState)
		return nullptr;
	auto state = static_cast<RtldThreadState *>(tcb->rtldThreadState);
	size_t slot = static_cast<uint32_t>(id);
	auto revision = __atomic_load_n(&tlsRetirementRevision, __ATOMIC_ACQUIRE);
	if (revision != UINT64_MAX && revision == state->revision && slot < state->cache.size()
			&& state->cache[slot].id == id)
		return state->cache[slot].pointer;

	frg::unique_lock lock{*runtimeTlsMapLock};
	revision = tlsRetirementRevision;
	auto value = tlsAddressLocked(tcb, id);
	if (state->cache.size() < state->staged.size()) {
		state->cache = std::move(state->staged);
		state->revision = 0;
	}
	if (revision != state->revision) {
		for (size_t i = 0; i < state->cache.size(); ++i) {
			auto object = i < runtimeTlsMap->indices.size() ? runtimeTlsMap->indices[i] : nullptr;
			auto module = object ? object->tlsId() : 0;
			state->cache[i] = {module, tlsAddressLocked(tcb, module)};
		}
		state->revision = revision;
	} else if (value && slot < state->cache.size()) {
		state->cache[slot] = {id, value};
	}
	return value;
}

void retireGultallTls(SharedObject *object) {
	if (object->tlsModel != TlsModel::dynamic)
		return;
	frg::unique_lock lock{*runtimeTlsMapLock};
	auto slot = object->tlsIndex;
	if (object->tlsPublished) {
		auto revision = tlsRetirementRevision;
		if (revision != UINT64_MAX)
			__atomic_store_n(&tlsRetirementRevision, revision + 1, __ATOMIC_RELEASE);
	}
	object->tlsPublished = false;
	runtimeTlsMap->indices[slot] = nullptr;
	for (auto tcb : runtimeTlsMap->tcbs) {
		if (slot >= tcb->dtvSize || !tcb->dtvPointers[slot])
			continue;
		auto block = tcb->dtvPointers[slot];
		tcb->dtvPointers[slot] = nullptr;
		getAllocator().free(block);
	}
}

extern "C" [[gnu::visibility("default")]]
void __gultall_rtld_retire_thread(Tcb *tcb) {
	frg::unique_lock lock{*runtimeTlsMapLock};
	auto &threads = runtimeTlsMap->tcbs;
	for (size_t i = 0; i < threads.size(); ++i) {
		if (threads[i] == tcb) {
			threads[i] = threads[threads.size() - 1];
			threads.pop();
			freeThreadSlots(tcb);
			if (tcb->rtldDladdrNames)
				getAllocator().free(tcb->rtldDladdrNames);
			tcb->rtldDladdrNames = nullptr;
			return;
		}
	}
}
#endif

Tcb *allocateTcb() {
	frg::unique_lock lock{*runtimeTlsMapLock};
	size_t tlsInitialSize = runtimeTlsMap->initialLimit;

	// To make sure that both the TCB and TLS data are sufficiently aligned, allocate
	// slightly more than necessary and adjust alignment afterwards.
	size_t alignOverhead = frg::max(alignof(Tcb), tlsMaxAlignment);
	size_t allocSize;
	if (__builtin_add_overflow(tlsInitialSize, sizeof(Tcb), &allocSize)
			|| __builtin_add_overflow(allocSize, alignOverhead, &allocSize))
		return nullptr;
	void *rawAllocation = getAllocator().allocate(allocSize);
	if (!rawAllocation)
		return nullptr;

	using LocalKeys = frg::array<Tcb::LocalKey, PTHREAD_KEYS_MAX>;
	void *keysMemory = getAllocator().allocate(sizeof(LocalKeys));
	if (!keysMemory) {
		getAllocator().free(rawAllocation);
		return nullptr;
	}

#ifndef MLIBC_GULTALL_SHARED_RTLD
	size_t dtvCount = runtimeTlsMap->indices.size();
	size_t dtvBytes;
	if (__builtin_mul_overflow(dtvCount, sizeof(void *), &dtvBytes)) {
		getAllocator().free(keysMemory);
		getAllocator().free(rawAllocation);
		return nullptr;
	}
	void **dtvPointers = nullptr;
	if (dtvCount) {
		dtvPointers = static_cast<void **>(getAllocator().allocate(dtvBytes));
		if (!dtvPointers) {
			getAllocator().free(keysMemory);
			getAllocator().free(rawAllocation);
			return nullptr;
		}
		memset(dtvPointers, 0, dtvBytes);
	}
#endif

	memset(rawAllocation, 0, allocSize);
	auto allocation = reinterpret_cast<uintptr_t>(rawAllocation);

	uintptr_t tlsAddress, tcbAddress;
	if constexpr (tlsAboveTp) {
		// Here we must satisfy two requirements of the TCB and the TLS data:
		//   1. One should follow the other immediately in memory. We do this so that
		//      we can simply add or subtract sizeof(Tcb) to obtain the address of the other.
		//   2. Both should be sufficiently aligned.
		// To do this, we will fix whichever address has stricter alignment requirements, and
		// derive the other from it.
		if (tlsMaxAlignment > alignof(Tcb)) {
			tlsAddress = alignUp(allocation + sizeof(Tcb), tlsMaxAlignment);
			tcbAddress = tlsAddress - sizeof(Tcb);
		} else {
			tcbAddress = alignUp(allocation, alignof(Tcb));
			tlsAddress = tcbAddress + sizeof(Tcb);
		}
		__ensure((tlsAddress & (tlsMaxAlignment - 1)) == 0);
		__ensure(tlsAddress == tcbAddress + sizeof(Tcb));
	} else {
		// The TCB should be aligned such that the preceding blocks are aligned too.
		tcbAddress = alignUp(allocation + tlsInitialSize, alignOverhead);
		tlsAddress = tcbAddress - tlsInitialSize;
	}
	__ensure((tcbAddress & (alignof(Tcb) - 1)) == 0);

	if (rtldConfig.debugVerbose) {
		mlibc::infoLogger() << "rtld: tcb allocated at " << (void *)tcbAddress
				<< ", size = 0x" << frg::hex_fmt{sizeof(Tcb)} << frg::endlog;
		mlibc::infoLogger() << "rtld: tls allocated at " << (void *)tlsAddress
				<< ", size = 0x" << frg::hex_fmt{tlsInitialSize} << frg::endlog;
	}

	Tcb *tcb_ptr = new ((char *)tcbAddress) Tcb;
	tcb_ptr->selfPointer = tcb_ptr;

	tcb_ptr->stackCanary = __stack_chk_guard;
	tcb_ptr->cancelBits = tcbCancelEnableBit;
	tcb_ptr->didExit = 0;
	tcb_ptr->isJoinable = 1;
	memset(&tcb_ptr->returnValue, 0, sizeof(tcb_ptr->returnValue));
	tcb_ptr->cxaThreadExitHandlers = nullptr;
	tcb_ptr->localKeys = new (keysMemory) LocalKeys{};
#ifdef MLIBC_GULTALL_SHARED_RTLD
	if (!registerThreadSlots(tcb_ptr)) {
		getAllocator().free(keysMemory);
		getAllocator().free(rawAllocation);
		return nullptr;
	}
#else
	tcb_ptr->dtvSize = dtvCount;
	tcb_ptr->dtvPointers = dtvPointers;
	for(size_t i = 0; i < dtvCount; ++i) {
		auto object = runtimeTlsMap->indices[i];
		if(object->tlsModel == TlsModel::initial) {
			if constexpr (tlsAboveTp) {
				tcb_ptr->dtvPointers[i] = reinterpret_cast<char *>(tcb_ptr) + sizeof(Tcb) + object->tlsOffset;
			} else {
				tcb_ptr->dtvPointers[i] = reinterpret_cast<char *>(tcb_ptr) + object->tlsOffset;
			}
		} else if(object->tlsModel == TlsModel::dynamic) {
			size_t align = object->tlsAlignment ? object->tlsAlignment : 1;
			auto buffer = getAllocator().allocate_aligned(align, object->tlsSegmentSize);
			if (!buffer) {
				for (size_t j = 0; j < i; ++j) {
					if (runtimeTlsMap->indices[j]->tlsModel == TlsModel::dynamic)
						getAllocator().free(dtvPointers[j]);
				}
				if (dtvPointers)
					getAllocator().free(dtvPointers);
				getAllocator().free(keysMemory);
				getAllocator().free(rawAllocation);
				return nullptr;
			}
			__ensure(!(reinterpret_cast<uintptr_t>(buffer) & (align - 1)));
			memset(buffer, 0, object->tlsSegmentSize);
			memcpy(buffer, object->tlsImagePtr, object->tlsImageSize);
			tcb_ptr->dtvPointers[i] = buffer;
		}
	}

	if (!runtimeTlsMap->tcbs.try_reserve(runtimeTlsMap->tcbs.size() + 1)) {
		for (size_t j = 0; j < dtvCount; ++j) {
			if (runtimeTlsMap->indices[j]->tlsModel == TlsModel::dynamic)
				getAllocator().free(dtvPointers[j]);
		}
		if (dtvPointers)
			getAllocator().free(dtvPointers);
		getAllocator().free(keysMemory);
		getAllocator().free(rawAllocation);
		return nullptr;
	}
	runtimeTlsMap->tcbs.push_back(tcb_ptr);

#endif
	return tcb_ptr;
}

// Allocate TLS, TCB, key table, DTV and port state in one mapping. Native
// threads can release this mapping after their final TCB access, including
// while exiting on a detached thread. The static TLS layout cannot grow.
extern "C" [[gnu::visibility("default")]]
Tcb *__rtld_allocateNativeThread(size_t stateSize, void **state, void **mapping,
		size_t *mappingSize) {
	if constexpr (tlsAboveTp)
		return nullptr;
	frg::unique_lock lock{*runtimeTlsMapLock};
#ifndef MLIBC_GULTALL_SHARED_RTLD
	for (auto object : runtimeTlsMap->indices) {
		if (object->tlsModel != TlsModel::initial)
			return nullptr;
	}
#endif
	using Keys = frg::array<Tcb::LocalKey, PTHREAD_KEYS_MAX>;
	size_t size = runtimeTlsMap->initialLimit;
	size_t dtvSize = runtimeTlsMap->indices.size();
	size_t dtvBytes;
	size_t alignment = frg::max(alignof(Tcb), tlsMaxAlignment);
	if (__builtin_mul_overflow(dtvSize, sizeof(void *), &dtvBytes)
			|| __builtin_add_overflow(size, alignment + sizeof(Tcb), &size)
			|| __builtin_add_overflow(size, alignof(Keys) + sizeof(Keys), &size)
			|| __builtin_add_overflow(size, alignof(void *) + alignof(max_align_t), &size)
			|| __builtin_add_overflow(size, dtvBytes, &size)
			|| __builtin_add_overflow(size, stateSize, &size))
		return nullptr;
	void *allocation;
	if (mlibc::sysdep<AnonAllocate>(size, &allocation))
		return nullptr;
	memset(allocation, 0, size);
	uintptr_t base = reinterpret_cast<uintptr_t>(allocation);
	uintptr_t tcbAddress = alignUp(base + runtimeTlsMap->initialLimit, alignment);
	auto tcb = new (reinterpret_cast<void *>(tcbAddress)) Tcb;
	tcb->cancelBits = tcbCancelEnableBit;
	uintptr_t keys = alignUp(tcbAddress + sizeof(Tcb), alignof(Keys));
	uintptr_t dtv = alignUp(keys + sizeof(Keys), alignof(void *));
	tcb->selfPointer = tcb;
	tcb->stackCanary = __stack_chk_guard;
	tcb->localKeys = new (reinterpret_cast<void *>(keys)) Keys{};
#ifdef MLIBC_GULTALL_SHARED_RTLD
	if (!registerThreadSlots(tcb)) {
		mlibc::sysdep<AnonFree>(allocation, size);
		return nullptr;
	}
#else
	tcb->dtvSize = dtvSize;
	tcb->dtvPointers = reinterpret_cast<void **>(dtv);
	for (size_t i = 0; i < dtvSize; ++i)
		tcb->dtvPointers[i] = reinterpret_cast<char *>(tcb) + runtimeTlsMap->indices[i]->tlsOffset;
	initTlsObjects(tcb, globalScope->_objects, false);
#endif
	*state = reinterpret_cast<void *>(alignUp(dtv + dtvBytes, alignof(max_align_t)));
	*mapping = allocation;
	*mappingSize = size;
	return tcb;
}

#ifdef MLIBC_GULTALL_SHARED_RTLD
void *tryAccessDtv(SharedObject *object) {
	return object && object->tlsModel != TlsModel::null
			? gultallTlsAddress(object->tlsId()) : nullptr;
}
void *accessDtv(SharedObject *object) {
	auto result = tryAccessDtv(object);
	__ensure(result);
	return result;
}
#else
void *accessDtv(SharedObject *object) {
	Tcb *tcb_ptr = mlibc::get_current_tcb();
	size_t size = __atomic_load_n(&tcb_ptr->dtvSize, __ATOMIC_ACQUIRE);
	__ensure(object->tlsIndex < size);
	void **pointers = __atomic_load_n(&tcb_ptr->dtvPointers, __ATOMIC_ACQUIRE);
	void *ptr = pointers[object->tlsIndex];
	__ensure(ptr);
	return (void *)((char *)ptr + TLS_DTV_OFFSET);
}

void *tryAccessDtv(SharedObject *object) {
	Tcb *tcb_ptr = mlibc::get_current_tcb();

	size_t size = __atomic_load_n(&tcb_ptr->dtvSize, __ATOMIC_ACQUIRE);
	if (object->tlsIndex >= size)
		return nullptr;
	void **pointers = __atomic_load_n(&tcb_ptr->dtvPointers, __ATOMIC_ACQUIRE);
	void *ptr = pointers[object->tlsIndex];
	if (!ptr)
		return nullptr;

	return (void *)((char *)ptr + TLS_DTV_OFFSET);
}

#endif

// --------------------------------------------------------
// ObjectSymbol
// --------------------------------------------------------

ObjectSymbol::ObjectSymbol(SharedObject *object, const elf_sym *symbol)
: _object(object), _symbol(symbol) { }

const char *ObjectSymbol::getString() {
	__ensure(_symbol->st_name != 0);
	return (const char *)(_object->baseAddress
			+ _object->stringTableOffset + _symbol->st_name);
}

uintptr_t ObjectSymbol::virtualAddress() {
	auto bind = ELF_ST_BIND(_symbol->st_info);
	__ensure(bind == STB_GLOBAL || bind == STB_WEAK || bind == STB_GNU_UNIQUE || bind == STB_LOCAL);
	__ensure(_symbol->st_shndx != SHN_UNDEF);

	if (ELF_ST_TYPE(_symbol->st_info) == STT_GNU_IFUNC)
		return handleIfunc(_object->baseAddress + _symbol->st_value);

	if (_symbol->st_shndx == SHN_ABS)
		return _symbol->st_value;
	return _object->baseAddress + _symbol->st_value;
}

size_t ObjectSymbol::size() {
	return _symbol->st_size;
}

bool ObjectSymbol::contains(uintptr_t addr) {
	if(!size() && virtualAddress() == addr)
		return true;

	if(size() && addr >= virtualAddress() && addr < (virtualAddress() + size()))
		return true;

	return false;
}

// --------------------------------------------------------
// Scope
// --------------------------------------------------------

uint32_t elf64Hash(frg::string_view string) {
	uint32_t h = 0, g;

	for(size_t i = 0; i < string.size(); ++i) {
		h = (h << 4) + (uint32_t)string[i];
		g = h & 0xF0000000;
		if(g)
			h ^= g >> 24;
		h &= 0x0FFFFFFF;
	}

	return h;
}

uint32_t gnuHash(frg::string_view string) {
    uint32_t h = 5381;
	for(size_t i = 0; i < string.size(); ++i)
        h = (h << 5) + h + string[i];
    return h;
}

// TODO: move this to some namespace or class?
frg::optional<ObjectSymbol> resolveInObject(SharedObject *object, frg::string_view string,
		frg::optional<SymbolVersion> version) {
	// Checks if the symbol can be used to satisfy the dependency.
	auto eligible = [&] (ObjectSymbol cand) {
		if(cand.symbol()->st_shndx == SHN_UNDEF)
			return false;
#ifdef MLIBC_GULTALL_SHARED_RTLD
		const auto visibility = cand.symbol()->st_other & 3;
		if (visibility == 1 || visibility == 2) // STV_INTERNAL or STV_HIDDEN.
			return false;
#endif

		auto bind = ELF_ST_BIND(cand.symbol()->st_info);
		if(bind != STB_GLOBAL && bind != STB_WEAK && bind != STB_GNU_UNIQUE)
			return false;

		return true;
	};

	// Checks if the symbol's version matches the desired version.
	auto correctVersion = [&] (SymbolVersion candVersion) {
		if (object->definedVersions.size())
    		__ensure(!candVersion.isLocal());

		// Caller requested default version, ...
		// ... and this symbol matches.
		if(!version && (candVersion.isDefault() || candVersion.isGlobal() || candVersion.isLocal()))
			return true;
		// ... but this symbol isn't the default.
		if(!version)
			return false;

		// Caller has requested an unversioned symbol.
		// LLD prior to version 22, and binutils between versions 2.35 and 2.45
		// produce a global version symbol for this case, while newer ones produce
		// a local version symbol.
		// In this case, accept either the global, default, or local version.
		if((version->isLocal() || version->isGlobal())
				&& (candVersion.isGlobal() || candVersion.isDefault() || candVersion.isLocal()))
			return true;

		// Otherwise, make sure the version is correct.
		return *version == candVersion;
	};

	if (object->hashStyle == HashStyle::systemV) {
		auto hash_table = (Elf64_Word *)(object->baseAddress + object->hashTableOffset);
		Elf64_Word num_buckets = hash_table[0];
		auto bucket = elf64Hash(string) % num_buckets;

		auto index = hash_table[2 + bucket];
		while(index != 0) {
			auto [cand, ver] = object->getSymbolByIndex(index);
			if(eligible(cand) && frg::string_view{cand.getString()} == string && correctVersion(ver))
				return cand;

			index = hash_table[2 + num_buckets + index];
		}

		return frg::optional<ObjectSymbol>{};
	}else{
		__ensure(object->hashStyle == HashStyle::gnu);

		auto hash_table = reinterpret_cast<const GnuHashTableHeader *>(object->baseAddress
				+ object->hashTableOffset);
		auto buckets = reinterpret_cast<const uint32_t *>(object->baseAddress
				+ object->hashTableOffset + sizeof(GnuHashTableHeader)
				+ hash_table->bloomSize * sizeof(elf_addr));
		auto chains = reinterpret_cast<const uint32_t *>(object->baseAddress
				+ object->hashTableOffset + sizeof(GnuHashTableHeader)
				+ hash_table->bloomSize * sizeof(elf_addr)
				+ hash_table->nBuckets * sizeof(uint32_t));

		// TODO: Use the bloom filter.

		// The symbols of a given bucket are contiguous in the table.
		auto hash = gnuHash(string);
		auto index = buckets[hash % hash_table->nBuckets];

		if(!index)
			return frg::optional<ObjectSymbol>{};

		while(true) {
			// chains[] contains an array of hashes, parallel to the symbol table.
			auto chash = chains[index - hash_table->symbolOffset];
			if ((chash & ~1) == (hash & ~1)) {
				auto [cand, ver] = object->getSymbolByIndex(index);
				if(eligible(cand) && frg::string_view{cand.getString()} == string && correctVersion(ver))
					return cand;
			}

			// If we hit the end of the chain, the symbol is not present.
			if(chash & 1)
				return frg::optional<ObjectSymbol>{};
			index++;
		}
	}
}

frg::optional<ObjectSymbol> Scope::_resolveNext(frg::string_view string,
		SharedObject *target, frg::optional<SymbolVersion> version) {
	// Skip objects until we find the target, and only look for symbols after that.
	size_t i;
	for (i = 0; i < _objects.size(); i++) {
		if (_objects[i] == target)
			break;
	}

	if (i == _objects.size()) {
		mlibc::infoLogger() << "rtld: object passed to Scope::resolveAfter was not found" << frg::endlog;
		return frg::optional<ObjectSymbol>();
	}

	for (i = i + 1; i < _objects.size(); i++) {
		if(_objects[i]->isMainObject)
			continue;

		frg::optional<ObjectSymbol> p = resolveInObject(_objects[i], string, version);
		if(p)
			return p;
	}

	return frg::optional<ObjectSymbol>();
}

Scope::Scope(bool isGlobal)
: isGlobal{isGlobal}, _objects(getAllocator()) { }

void Scope::appendObject(SharedObject *object) {
	// Don't insert duplicates.
	for (auto obj : _objects) {
		if (obj == object)
			return;
	}

	_objects.push(object);
}

frg::optional<ObjectSymbol> Scope::resolveGlobalOrLocal(Scope &globalScope,
		Scope *localScope, frg::string_view string, uint64_t skipRts, ResolveFlags flags,
		frg::optional<SymbolVersion> version) {
	auto sym = globalScope.resolveSymbol(string, skipRts, flags | skipGlobalAfterRts, version);
	if(!sym && localScope)
		sym = localScope->resolveSymbol(string, skipRts, flags | skipGlobalAfterRts, version);
	return sym;
}

frg::optional<ObjectSymbol> Scope::resolveGlobalOrLocalNext(Scope &globalScope,
		Scope *localScope, frg::string_view string, SharedObject *origin,
		frg::optional<SymbolVersion> version) {
	auto sym = globalScope._resolveNext(string, origin, version);
	if(!sym && localScope) {
		sym = localScope->_resolveNext(string, origin, version);
	}
	return sym;
}

// TODO: let this return uintptr_t
frg::optional<ObjectSymbol> Scope::resolveSymbol(frg::string_view string,
		uint64_t skipRts, ResolveFlags flags,
		frg::optional<SymbolVersion> version) {
	for (auto object : _objects) {
#ifdef MLIBC_GULTALL_SHARED_RTLD
		if (object->closing || (!skipRts && !object->committed))
			continue;
#endif
		if((flags & resolveCopy) && object->isMainObject)
			continue;
		if((flags & skipGlobalAfterRts) && object->globalRts > skipRts) {
			// globalRts should be monotone increasing for objects in the global scope,
			// so as an optimization we can break early here.
			// TODO: If we implement DT_SYMBOLIC, this assumption fails.
			if(isGlobal)
				break;
			else
				continue;
		}

		frg::optional<ObjectSymbol> p = resolveInObject(object, string, version);
		if(p)
			return p;
	}

	return frg::optional<ObjectSymbol>();
}

// --------------------------------------------------------
// Loader
// --------------------------------------------------------

Loader::Loader(Scope *scope, SharedObject *mainExecutable, bool is_initial_link, uint64_t rts)
: _mainExecutable{mainExecutable}, _loadScope{scope}, _isInitialLink{is_initial_link},
		_linkRts{rts}, _linkBfs{getAllocator()}, _initQueue{getAllocator()} { }

bool Loader::_buildLinkBfs(SharedObject *root) {
	__ensure(_linkBfs.empty());
	if (!_linkBfs.try_reserve(1))
		return false;
	_linkBfs.push(root);

	// Loop over indices (not iterators) here: We are adding elements in the loop!
	for(size_t i = 0; i < _linkBfs.size(); i++) {
		auto current = _linkBfs[i];

		// At this point the object is loaded and we can fill in its debug struct,
		// the linked list fields will be filled later.
		current->linkMap.base = current->baseAddress;
		current->linkMap.name = current->path.data();
		current->linkMap.dynv = current->dynamic;

		__ensure((current->tlsAlignment & (current->tlsAlignment - 1)) == 0);

		if (_isInitialLink && current->tlsAlignment > tlsMaxAlignment) {
			tlsMaxAlignment = current->tlsAlignment;
		}

		for (auto dependency : current->dependencies) {
			bool seen = false;
			for (auto linked : _linkBfs)
				seen |= linked == dependency;
			if (!seen) {
				if (!_linkBfs.try_reserve(_linkBfs.size() + 1))
					return false;
				_linkBfs.push(dependency);
			}
		}
	}
	return true;
}


#ifdef MLIBC_GULTALL_SHARED_RTLD
bool Loader::_prepareInitOrder() {
	constexpr size_t none = SIZE_MAX;
	struct Node {
		size_t visit = SIZE_MAX;
		size_t low = SIZE_MAX;
		size_t parent = SIZE_MAX;
		size_t nextDependency = 0;
		size_t component = SIZE_MAX;
		size_t firstMember = SIZE_MAX;
		size_t nextMember = SIZE_MAX;
	};
	frg::vector<Node, MemoryAllocator> nodes{getAllocator()};
	frg::vector<size_t, MemoryAllocator> pending{getAllocator()};
	frg::vector<size_t, MemoryAllocator> components{getAllocator()};
	const auto count = _linkBfs.size();
	if (!nodes.try_resize(count, Node{}) || !pending.try_reserve(count)
			|| !components.try_reserve(count))
		return false;

	for (size_t i = 0; i < count; ++i)
		_linkBfs[i]->initGraphIndex = i;

	// Iterative Tarjan traversal. The DFS parent is separate from the stack
	// of visited nodes whose strongly connected component is still open.
	size_t sequence = 0;
	auto enter = [&](size_t index, size_t parent) {
		auto &node = nodes[index];
		node.parent = parent;
		node.visit = node.low = sequence++;
		pending.push(index);
	};
	for (size_t start = 0; start < count; ++start) {
		if (_linkBfs[start]->wasInitialized || nodes[start].visit != none)
			continue;
		enter(start, none);
		for (size_t index = start; index != none;) {
			auto &node = nodes[index];
			auto &dependencies = _linkBfs[index]->dependencies;
			if (node.nextDependency < dependencies.size()) {
				auto object = dependencies[node.nextDependency++];
				if (object->wasInitialized)
					continue;
				auto child = object->initGraphIndex;
				auto &edge = nodes[child];
				if (edge.visit == none) {
					enter(child, index);
					index = child;
				} else if (edge.component == none && edge.visit < node.low) {
					node.low = edge.visit;
				}
				continue;
			}

			if (node.low == node.visit) {
				components.push(index);
				size_t member;
				do {
					member = pending.back();
					pending.pop();
					nodes[member].component = index;
				} while (member != index);
			}
			index = node.parent;
			if (index != none && node.low < nodes[index].low)
				nodes[index].low = node.low;
		}
	}

	// Tarjan completes dependency components first. Collect each component's
	// members in breadth-first discovery order, independent of the DFS order.
	for (size_t i = count; i-- > 0;) {
		auto &node = nodes[i];
		if (node.component == none)
			continue;
		auto &head = nodes[node.component].firstMember;
		node.nextMember = head;
		head = i;
	}
	for (auto component : components)
		for (auto i = nodes[component].firstMember; i != none; i = nodes[i].nextMember)
			_initQueue.push(_linkBfs[i]);
	return true;
}

bool Loader::_relocateGultall(SharedObject *object) {
	uintptr_t rela = 0, jump = 0;
	size_t relaBytes = 0, jumpBytes = 0;
	for (size_t i = 0; i < object->dynamicCount; ++i) {
		const auto &d = object->dynamic[i];
		switch (d.d_tag) {
		case DT_RELA: rela = d.d_un.d_ptr; break;
		case DT_RELASZ: relaBytes = d.d_un.d_val; break;
		case DT_JMPREL: jump = d.d_un.d_ptr; break;
		case DT_PLTRELSZ: jumpBytes = d.d_un.d_val; break;
		}
	}

	for (auto [offset, bytes] : {frg::tuple{rela, relaBytes}, frg::tuple{jump, jumpBytes}}) {
		auto table = reinterpret_cast<const elf_rela *>(object->baseAddress + offset);
		for (size_t i = 0; i < bytes / sizeof(elf_rela); ++i) {
			const auto &rel = table[i];
			auto type = ELF_R_TYPE(rel.r_info);
			if (type == R_NONE)
				continue;
			auto index = ELF_R_SYM(rel.r_info);
			frg::optional<ObjectSymbol> definition;
			if (index) {
				auto [reference, version] = object->getSymbolByIndex(index);
				const auto sym = reference.symbol();
				if (sym->st_shndx != SHN_UNDEF
						&& (ELF_ST_BIND(sym->st_info) == STB_LOCAL
						|| (sym->st_other & 3) != 0)) {
					definition = reference;
				} else {
					definition = Scope::resolveGlobalOrLocal(*globalScope, object->localScope,
							reference.getString(), object->objectRts, 0, version);
				}
				if (!definition && ELF_ST_BIND(sym->st_info) != STB_WEAK)
					return false;
			}
			auto provider = definition ? definition->object() : object;
			bool tls = type == R_TLS_DTPMOD || type == R_TLS_DTPREL || type == R_TLS_TPREL;
			if (definition) {
				if ((ELF_ST_TYPE(definition->symbol()->st_info) == STT_TLS) != tls)
					return false;
				if (provider != object) {
					bool seen = false;
					for (auto edge : object->providers)
						seen |= edge == provider;
					if (!seen) {
						if (!object->providers.try_reserve(object->providers.size() + 1))
							return false;
						object->providers.push(provider);
					}
				}
			}
			uintptr_t value = 0;
			switch (type) {
			case R_RELATIVE:
				value = object->baseAddress + rel.r_addend;
				break;
			case R_JUMP_SLOT:
			case R_GLOB_DAT:
				value = definition ? definition->virtualAddress() : 0;
				break;
			case R_ABSOLUTE:
				value = (definition ? definition->virtualAddress() : 0) + rel.r_addend;
				break;
			case R_TLS_DTPMOD:
				if (index && !definition)
					break;
				if (provider->tlsModel == TlsModel::null)
					return false;
				value = provider->tlsId();
				break;
			case R_TLS_DTPREL:
				value = (definition ? definition->symbol()->st_value : 0) + rel.r_addend;
				if (provider->tlsModel == TlsModel::null || value >= provider->tlsSegmentSize)
					return false;
				break;
			case R_TLS_TPREL:
				if (provider->tlsModel != TlsModel::initial)
					return false;
				value = provider->tlsOffset + (definition ? definition->symbol()->st_value : 0)
						+ rel.r_addend;
				break;
			default:
				return false;
			}
			memcpy(reinterpret_cast<void *>(object->baseAddress + rel.r_offset), &value,
					sizeof(value));
		}
	}
	return true;
}
#endif

#ifdef MLIBC_GULTALL_RTLD_TESTS
namespace {
int tlsWindowMode;
int tlsWindowState;
int tlsWindowRelease;
} // namespace

extern "C" [[gnu::visibility("default")]]
void __gultall_test_rtld_tls_window_arm(int mode) {
	__atomic_store_n(&tlsWindowState, 0, __ATOMIC_RELEASE);
	__atomic_store_n(&tlsWindowRelease, 0, __ATOMIC_RELEASE);
	__atomic_store_n(&tlsWindowMode, mode, __ATOMIC_RELEASE);
}

extern "C" [[gnu::visibility("default")]]
int __gultall_test_rtld_tls_window_state(void) {
	return __atomic_load_n(&tlsWindowState, __ATOMIC_ACQUIRE);
}

extern "C" [[gnu::visibility("default")]]
void __gultall_test_rtld_tls_window_release(void) {
	__atomic_store_n(&tlsWindowRelease, 1, __ATOMIC_RELEASE);
	mlibc::sysdep<FutexWake>(&tlsWindowRelease, true);
}
#endif

bool Loader::linkObjects(SharedObject *root) {
	size_t capacity;
	if (!_buildLinkBfs(root) || !_initQueue.try_reserve(_linkBfs.size())
			|| __builtin_add_overflow(_loadScope->_objects.size(), _linkBfs.size(), &capacity)
			|| !_loadScope->_objects.try_reserve(capacity))
		return false;
#ifdef MLIBC_GULTALL_SHARED_RTLD
	if (!_prepareInitOrder())
		return false;
#endif
	auto previousTlsMapSize = _buildTlsMaps();
	if (previousTlsMapSize == SIZE_MAX)
		return false;
#ifdef MLIBC_GULTALL_RTLD_TESTS
	int tlsWindow = 0;
	if (!_isInitialLink) {
		tlsWindow = __atomic_exchange_n(&tlsWindowMode, 0, __ATOMIC_ACQ_REL);
		if (tlsWindow) {
			__atomic_store_n(&tlsWindowState, 1, __ATOMIC_RELEASE);
			while (!__atomic_load_n(&tlsWindowRelease, __ATOMIC_ACQUIRE))
				mlibc::sysdep<FutexWait>(&tlsWindowRelease, 0, nullptr);
		}
	}
#endif

	// Promote objects to the desired scope.
	for(auto object : _linkBfs) {
		if (object->globalRts == 0 && _loadScope->isGlobal)
			object->globalRts = _linkRts;

		_loadScope->appendObject(object);
	}

	// Process regular relocations.
	for(auto object : _linkBfs) {
		// Some objects have already been linked before.
		if(object->objectRts < _linkRts || object->wasLinked)
			continue;

		if(object->dynamic == nullptr)
			continue;

		if(rtldConfig.debugVerbose)
			mlibc::infoLogger() << "rtld: Linking " << object->name << frg::endlog;

		__ensure(!object->wasLinked);

#ifdef MLIBC_GULTALL_SHARED_RTLD
		if (!_relocateGultall(object))
			return false;
#else
		_processStaticRelocations(object);
		_processLazyRelocations(object);
#endif
	}

#ifdef MLIBC_GULTALL_SHARED_RTLD
	// A failed RELRO transition must not publish new per-thread allocations.
	for (auto object : _linkBfs) {
		if ((!object->wasLinked || _isInitialLink) && object->relroSize
				&& pd_native_mprotect(object->relroBase, object->relroSize, 1, 1))
			return false;
	}
#endif

	// TLS images can contain relocations themselves. Publish their DTV entries only
	// after those relocations have been applied.
#ifdef MLIBC_GULTALL_RTLD_TESTS
	if (tlsWindow == 2)
		mlibc::setTestAllocationBudget(1);
#endif
	bool publishedTls = _publishTlsMaps(previousTlsMapSize);
#ifdef MLIBC_GULTALL_RTLD_TESTS
	if (tlsWindow == 2)
		mlibc::setTestAllocationBudget(SIZE_MAX);
#endif
	if (!publishedTls)
		return false;

	// Process copy relocations.
	for(auto object : _linkBfs) {
		if(!object->isMainObject)
			continue;

		// Some objects have already been linked before.
		if(object->objectRts < _linkRts || object->wasLinked)
			continue;

		if(object->dynamic == nullptr)
			continue;

		processLateRelocations(object);
	}

#if MLIBC_STATIC_BUILD
	if (root->isMainObject) {
		if (__rela_iplt_start && __rela_iplt_end) {
			for (const elf_rela *r = __rela_iplt_start; r < __rela_iplt_end; r++) {
				Relocation rel{root, const_cast<elf_rela *>(r)};
				__ensure(rel.type() == R_IRELATIVE);
				rel.relocate(handleIfunc(rel.object()->baseAddress + rel.addend_rel()));
			}
		}

		if (__rel_iplt_start && __rel_iplt_end) {
			for (const elf_rel *r = __rel_iplt_start; r < __rel_iplt_end; r++) {
				Relocation rel{root, const_cast<elf_rel *>(r)};
				__ensure(rel.type() == R_IRELATIVE);
				rel.relocate(handleIfunc(rel.object()->baseAddress + rel.addend_rel()));
			}
		}
	}
#endif

	for(auto object : _linkBfs) {
		object->wasLinked = true;

		if(object->inLinkMap)
			continue;

		auto linkMap = reinterpret_cast<LinkMap*>(globalDebugInterface.head);

		object->linkMap.prev = linkMap;
		object->linkMap.next = linkMap->next;
		if(linkMap->next)
			linkMap->next->prev = &(object->linkMap);
		linkMap->next = &(object->linkMap);
		object->inLinkMap = true;
	}
	return true;
}

size_t Loader::_buildTlsMaps() {
	frg::unique_lock lock{*runtimeTlsMapLock};
	auto previousSize = runtimeTlsMap->indices.size();

#ifdef MLIBC_GULTALL_SHARED_RTLD
	auto &indices = runtimeTlsMap->indices;
	auto &generations = runtimeTlsMap->generations;
	if (indices.empty()) {
		if (!indices.try_reserve(1) || !generations.try_reserve(1))
			return SIZE_MAX;
		indices.push(nullptr);
		generations.push(0);
	}
	for (auto object : _linkBfs) {
		if (!object->tlsSegmentSize || object->tlsModel != TlsModel::null)
			continue;
		if (!_isInitialLink && object->haveStaticTls)
			return SIZE_MAX;
		size_t slot = 1;
		while (slot < indices.size() && indices[slot])
			++slot;
		if (slot == indices.size()) {
			if (slot >= UINT32_MAX || !indices.try_reserve(slot + 1)
					|| !generations.try_reserve(slot + 1))
				return SIZE_MAX;
			indices.push(nullptr);
			generations.push(0);
		}
		if (generations[slot] == UINT32_MAX)
			return SIZE_MAX;
		object->tlsGeneration = ++generations[slot];
		object->tlsIndex = slot;
		object->tlsModel = _isInitialLink ? TlsModel::initial : TlsModel::dynamic;
		indices[slot] = object;
		if (_isInitialLink) {
			auto offset = runtimeTlsMap->initialPtr;
			if (__builtin_add_overflow(offset, object->tlsSegmentSize, &offset)
					|| offset > size_t(PTRDIFF_MAX) - (object->tlsAlignment - 1))
				return SIZE_MAX;
			runtimeTlsMap->initialPtr = alignUp(offset, object->tlsAlignment);
			object->tlsOffset = -ssize_t(runtimeTlsMap->initialPtr);
		}
	}
	if (_isInitialLink)
		runtimeTlsMap->initialLimit = runtimeTlsMap->initialPtr;
#else

	if(_isInitialLink) {
		__ensure(runtimeTlsMap->initialPtr == 0);
		__ensure(runtimeTlsMap->initialLimit == 0);

		__ensure(!_linkBfs.empty());
		__ensure(_linkBfs.front()->isMainObject);

		for(auto object : _linkBfs) {
			__ensure(object->tlsModel == TlsModel::null);

			if(object->tlsSegmentSize == 0)
				continue;

			// Allocate an index for the object.
			object->tlsIndex = runtimeTlsMap->indices.size();
			runtimeTlsMap->indices.push_back(object);

			object->tlsModel = TlsModel::initial;

			if constexpr (tlsAboveTp) {
				size_t misalign = runtimeTlsMap->initialPtr & (object->tlsAlignment - 1);
				if(misalign)
					runtimeTlsMap->initialPtr += object->tlsAlignment - misalign;

				object->tlsOffset = runtimeTlsMap->initialPtr;
				runtimeTlsMap->initialPtr += object->tlsSegmentSize;
			} else {
				runtimeTlsMap->initialPtr += object->tlsSegmentSize;

				size_t misalign = runtimeTlsMap->initialPtr & (object->tlsAlignment - 1);
				if(misalign)
					runtimeTlsMap->initialPtr += object->tlsAlignment - misalign;

				object->tlsOffset = -runtimeTlsMap->initialPtr;
			}

			if(rtldConfig.debugVerbose)
				mlibc::infoLogger() << "rtld: TLS of " << object->name
						<< " mapped to 0x" << frg::hex_fmt{object->tlsOffset}
						<< ", size: " << object->tlsSegmentSize
						<< ", alignment: " << object->tlsAlignment << frg::endlog;
		}

		// Reserve some additional space for future libraries.
		runtimeTlsMap->initialLimit = runtimeTlsMap->initialPtr + 64;
	}else{
		for(auto object : _linkBfs) {
			if(object->tlsModel != TlsModel::null)
				continue;
			if(object->tlsSegmentSize == 0)
				continue;

			// Allocate an index for the object.
			object->tlsIndex = runtimeTlsMap->indices.size();
			runtimeTlsMap->indices.push_back(object);

			// There are some libraries (e.g. Mesa) that require static TLS even though
			// they expect to be dynamically loaded.
			if(object->haveStaticTls) {
				object->tlsModel = TlsModel::initial;

				if constexpr (tlsAboveTp) {
					size_t misalign = runtimeTlsMap->initialPtr & (object->tlsAlignment - 1);
					if(misalign)
						runtimeTlsMap->initialPtr += object->tlsAlignment - misalign;

					object->tlsOffset = runtimeTlsMap->initialPtr;
					runtimeTlsMap->initialPtr += object->tlsSegmentSize;
				} else {
					runtimeTlsMap->initialPtr += object->tlsSegmentSize;

					size_t misalign = runtimeTlsMap->initialPtr & (object->tlsAlignment - 1);
					if(misalign)
						runtimeTlsMap->initialPtr += object->tlsAlignment - misalign;

					object->tlsOffset = -runtimeTlsMap->initialPtr;
				}

				if(runtimeTlsMap->initialPtr > runtimeTlsMap->initialLimit)
						mlibc::panicLogger() << "rtld: Static TLS space exhausted while while"
								" allocating TLS for " << object->name << frg::endlog;

				if(rtldConfig.debugVerbose)
					mlibc::infoLogger() << "rtld: TLS of " << object->name
							<< " mapped to 0x" << frg::hex_fmt{object->tlsOffset}
							<< ", size: " << object->tlsSegmentSize
							<< ", alignment: " << object->tlsAlignment << frg::endlog;
			}else{
				object->tlsModel = TlsModel::dynamic;
			}
		}
	}

#endif
	return previousSize;
}

bool Loader::_publishTlsMaps(size_t previousSize) {
	frg::unique_lock lock{*runtimeTlsMapLock};
#ifdef MLIBC_GULTALL_SHARED_RTLD
	(void)previousSize;
	size_t count = runtimeTlsMap->indices.size();
	auto pending = [](SharedObject *object) {
		return object->tlsModel == TlsModel::dynamic && !object->tlsPublished;
	};

	// The active DTV and any previously funded owner cache remain intact
	// until allocations for the entire set of registered threads succeed.
	frg::scope_exit rollback{[&] {
		for (auto tcb : runtimeTlsMap->tcbs) {
			auto state = static_cast<RtldThreadState *>(tcb->rtldThreadState);
			auto pointers = state->pendingPointers ? state->pendingPointers : tcb->dtvPointers;
			size_t capacity = state->pendingPointers ? count : tcb->dtvSize;
			for (auto object : _linkBfs) {
				if (!pending(object) || object->tlsIndex >= capacity)
					continue;
				auto &block = pointers[object->tlsIndex];
				if (block)
					getAllocator().free(block);
				block = nullptr;
			}
			if (state->pendingPointers)
				getAllocator().free(state->pendingPointers);
			state->pendingPointers = nullptr;
			state->pendingCache = frg::vector<TlsCacheEntry, MemoryAllocator>{getAllocator()};
		}
	}};

	for (auto tcb : runtimeTlsMap->tcbs) {
		auto state = static_cast<RtldThreadState *>(tcb->rtldThreadState);
		if (state->cache.size() < count && state->staged.size() < count
				&& !state->pendingCache.try_resize(count, TlsCacheEntry{}))
			return false;
		if (tcb->dtvSize < count) {
			size_t bytes;
			if (__builtin_mul_overflow(count, sizeof(void *), &bytes))
				return false;
			state->pendingPointers = static_cast<void **>(getAllocator().allocate(bytes));
			if (!state->pendingPointers)
				return false;
			memset(state->pendingPointers, 0, bytes);
			if (tcb->dtvSize)
				memcpy(state->pendingPointers, tcb->dtvPointers, tcb->dtvSize * sizeof(void *));
		}
		auto pointers = state->pendingPointers ? state->pendingPointers : tcb->dtvPointers;
		for (auto object : _linkBfs) {
			if (!pending(object))
				continue;
			auto block = allocateTlsBlock(object);
			if (!block)
				return false;
			pointers[object->tlsIndex] = block;
		}
	}

	for (auto tcb : runtimeTlsMap->tcbs) {
		auto state = static_cast<RtldThreadState *>(tcb->rtldThreadState);
		if (!state->pendingCache.empty())
			state->staged = std::move(state->pendingCache);
		if (state->pendingPointers) {
			if (tcb->dtvPointers)
				getAllocator().free(tcb->dtvPointers);
			tcb->dtvPointers = state->pendingPointers;
			tcb->dtvSize = count;
			state->pendingPointers = nullptr;
		}
	}
	for (auto object : _linkBfs)
		if (object->tlsModel != TlsModel::null)
			object->tlsPublished = true;
	rollback.release();
#else
	size_t newSize = runtimeTlsMap->indices.size();

	for (auto tcb : runtimeTlsMap->tcbs) {
		if (tcb->didExit)
			continue;

		size_t size = __atomic_load_n(&tcb->dtvSize, __ATOMIC_ACQUIRE);
		void **pointers = __atomic_load_n(&tcb->dtvPointers, __ATOMIC_ACQUIRE);
		if (newSize > size) {
			void **ndtv = frg::construct_n<void *>(getAllocator(), newSize);
			memcpy(ndtv, pointers, sizeof(void *) * size);
			memset(ndtv + size, 0, sizeof(void *) * (newSize - size));
			pointers = ndtv;
		}

		// A TCB can be allocated after _buildTlsMaps() but before this function.
		// Refresh all newly assigned slots so such a TCB does not retain an
		// unrelocated copy of the TLS image.
		for (size_t i = previousSize; i < newSize; i++) {
			auto object = runtimeTlsMap->indices[i];
			if (object->tlsModel == TlsModel::dynamic) {
				auto buffer = pointers[i];
				if (!buffer) {
					buffer = getAllocator().allocate(object->tlsSegmentSize);
					__ensure(!(reinterpret_cast<uintptr_t>(buffer) & (object->tlsAlignment - 1)));
					pointers[i] = buffer;
				}
				memset(buffer, 0, object->tlsSegmentSize);
				memcpy(buffer, object->tlsImagePtr, object->tlsImageSize);
			} else if (object->tlsModel == TlsModel::initial) {
				char *tls_ptr;
				if constexpr (tlsAboveTp) {
					tls_ptr = reinterpret_cast<char *>(tcb) + sizeof(Tcb) + object->tlsOffset;
				} else {
					tls_ptr = reinterpret_cast<char *>(tcb) + object->tlsOffset;
				}
				pointers[i] = tls_ptr;

				// Initialize the TLS segment for this thread as well.
				memset(tls_ptr, 0, object->tlsSegmentSize);
				memcpy(tls_ptr, object->tlsImagePtr, object->tlsImageSize);
			}
		}

		if (newSize > size) {
			// Note: We intentionally leak the old `dtvPointers` array here. Since other threads
			// can concurrently access their own TCB's `dtvPointers` lock-free, freeing the old
			// array immediately would lead to use-after-free races.
			__atomic_store_n(&tcb->dtvPointers, pointers, __ATOMIC_RELEASE);
			__atomic_store_n(&tcb->dtvSize, newSize, __ATOMIC_RELEASE);
		}
	}
#endif
	return true;
}

void Loader::initObjects(ObjectRepository *repository) {
	initTlsObjects(mlibc::get_current_tcb(), _linkBfs, true);

	if (_mainExecutable && _mainExecutable->preInitArray) {
		if (rtldConfig.debugVerbose)
			mlibc::infoLogger() << "rtld: Running DT_PREINIT_ARRAY functions" << frg::endlog;

		__ensure(_mainExecutable->isMainObject);
		__ensure(!_mainExecutable->wasInitialized);
		__ensure((_mainExecutable->preInitArraySize % sizeof(InitFuncPtr)) == 0);
		for(size_t i = 0; i < _mainExecutable->preInitArraySize / sizeof(InitFuncPtr); i++)
			_mainExecutable->preInitArray[i]();
	}

#ifndef MLIBC_GULTALL_SHARED_RTLD
	// Convert the breadth-first representation to a depth-first post-order representation,
	// so that every object is initialized *after* its dependencies.
	for(auto object : _linkBfs) {
		if(!object->scheduledForInit)
			_scheduleInit(object);
	}

#endif

	for(auto object : _initQueue) {
		if(!object->wasInitialized) {
			doInitialize(object);
			repository->addObjectToDestructQueue(object);
		}
	}
}

#ifndef MLIBC_GULTALL_SHARED_RTLD
// TODO: Use an explicit vector to reduce stack usage to O(1)?
void Loader::_scheduleInit(SharedObject *object) {
	// Here we detect cyclic dependencies.
	__ensure(!object->onInitStack);
	object->onInitStack = true;

	__ensure(!object->scheduledForInit);
	object->scheduledForInit = true;

	for(size_t i = 0; i < object->dependencies.size(); i++) {
		if(!object->dependencies[i]->scheduledForInit)
			_scheduleInit(object->dependencies[i]);
	}

	_initQueue.push(object);
	object->onInitStack = false;
}

#endif

// TODO: TLSDESC relocations aren't aarch64/x86_64 specific
#if defined(__aarch64__) || defined(__x86_64__)
extern "C" void *__mlibcTlsdescStatic(void *);
extern "C" void *__mlibcTlsdescDynamic(void *);

struct TlsdescData {
	uintptr_t tlsIndex;
	uintptr_t addend;
};
#endif

void Loader::_processRelocations(Relocation &rel) {
	// copy and irelative relocations have to be performed after all other relocations
	if(rel.type() == R_COPY || rel.type() == R_IRELATIVE)
		return;

	// resolve the symbol if there is a symbol
	frg::optional<ObjectSymbol> p;
	if(rel.symbol_index()) {
		auto [sym, ver] = rel.object()->getSymbolByIndex(rel.symbol_index());

		if (rel.object()->symbolicResolution)
			p = resolveInObject(rel.object(), sym.getString(), ver);

		if (!p)
			p = Scope::resolveGlobalOrLocal(*globalScope, rel.object()->localScope,
					sym.getString(), rel.object()->objectRts, 0, ver);

		if(!p) {
			if(ELF_ST_BIND(sym.symbol()->st_info) != STB_WEAK)
				mlibc::panicLogger() << "Unresolved load-time symbol "
						<< sym.getString() << " in object " << rel.object()->name << frg::endlog;

			if(rtldConfig.debugVerbose)
				mlibc::infoLogger() << "rtld: Unresolved weak load-time symbol "
						<< sym.getString() << " in object " << rel.object()->name << frg::endlog;
		}
	}

	switch(rel.type()) {
	case R_NONE:
		break;

	case R_JUMP_SLOT: {
		__ensure(!rel.addend_norel());
		uintptr_t symbol_addr = p ? p->virtualAddress() : 0;
		rel.relocate(symbol_addr);
	} break;

#if !defined(__riscv) && !defined(__loongarch64)
	// on some architectures, R_GLOB_DAT can be defined to other relocations
	case R_GLOB_DAT: {
		__ensure(rel.symbol_index());
		uintptr_t symbol_addr = p ? p->virtualAddress() : 0;
		rel.relocate(symbol_addr + rel.addend_norel());
	} break;
#endif

	case R_ABSOLUTE: {
		__ensure(rel.symbol_index());
		uintptr_t symbol_addr = p ? p->virtualAddress() : 0;
		rel.relocate(symbol_addr + rel.addend_rel());
	} break;

	case R_RELATIVE: {
		__ensure(!rel.symbol_index());
		rel.relocate(rel.object()->baseAddress + rel.addend_rel());
	} break;

	// DTPMOD and DTPREL are dynamic TLS relocations (for __tls_get_addr()).
	// TPOFF is a relocation to the initial TLS model.
	case R_TLS_DTPMOD: {
		// sets the first `sizeof(uintptr_t)` bytes of `struct __abi_tls_entry`
		// this means that we can just use the `SharedObject *` to resolve whatever we need
		__ensure(!rel.addend_rel());
		if(rel.symbol_index()) {
			__ensure(p);
			rel.relocate(elf_addr(p->object()));
		}else{
			if(rtldConfig.debugVerbose)
				mlibc::infoLogger() << "rtld: Warning: TLS_DTPMOD64 with no symbol in object "
					<< rel.object()->name << frg::endlog;
			rel.relocate(elf_addr(rel.object()));
		}
	} break;
	case R_TLS_DTPREL: {
		__ensure(rel.symbol_index());
		__ensure(p);
		rel.relocate(p->symbol()->st_value + rel.addend_rel() - TLS_DTV_OFFSET);
	} break;
	case R_TLS_TPREL: {
		uintptr_t off = rel.addend_rel();
		ssize_t tls_offset = 0;

		if(rel.symbol_index()) {
			__ensure(p);
			if(p->object()->tlsModel != TlsModel::initial)
				mlibc::panicLogger() << "rtld: In object " << rel.object()->name
						<< ": Static TLS relocation to symbol " << p->getString()
						<< " in dynamically loaded object "
						<< p->object()->name << frg::endlog;
			off += p->symbol()->st_value;
			tls_offset = p->object()->tlsOffset;
		}else{
			if(rtldConfig.debugVerbose)
				mlibc::infoLogger() << "rtld: Warning: TPOFF64 with no symbol"
						" in object " << rel.object()->name << frg::endlog;
			if(rel.object()->tlsModel != TlsModel::initial)
				mlibc::panicLogger() << "rtld: In object " << rel.object()->name
						<< ": Static TLS relocation to dynamically loaded object "
						<< rel.object()->name << frg::endlog;
			tls_offset = rel.object()->tlsOffset;
		}

		off += tls_offset + tlsOffsetFromTp;
		rel.relocate(off);
	} break;
// TODO: TLSDESC relocations aren't aarch64/x86_64 specific, but require an assembly implementation
// of the resolver functions
#if defined(__aarch64__) || defined(__x86_64__)
		case R_TLSDESC: {
			size_t symValue = 0;
			SharedObject *target = nullptr;

			if (rel.symbol_index()) {
				auto [sym, ver] = rel.object()->getSymbolByIndex(rel.symbol_index());
				auto p = Scope::resolveGlobalOrLocal(*globalScope, rel.object()->localScope, sym.getString(), rel.object()->objectRts, 0, ver);

				if (!p) {
					if (ELF_ST_BIND(sym.symbol()->st_info) != STB_WEAK) {
						mlibc::panicLogger() << "rtld: Unresolved TLSDESC for symbol "
							<< sym.getString() << " in object " << rel.object()->name << frg::endlog;
					}
					target = nullptr;
					symValue = 0;
				} else {
					target = p->object();
					if (p->symbol())
						symValue = p->symbol()->st_value;
				}
			} else {
				target = rel.object();
			}

			if (!target) {
				((uint64_t *)rel.destination())[0] = reinterpret_cast<uintptr_t>(&__mlibcTlsdescStatic);
				((uint64_t *)rel.destination())[1] = 0;
			} else if (target->tlsModel == TlsModel::initial) {
				((uint64_t *)rel.destination())[0] = reinterpret_cast<uintptr_t>(&__mlibcTlsdescStatic);
				uint64_t value = symValue + target->tlsOffset + tlsOffsetFromTp + rel.addend_norel();
				((uint64_t *)rel.destination())[1] = value;
			} else {
				// TODO: We should free this when the DSO gets destroyed
				auto data = frg::construct<TlsdescData>(getAllocator());
				data->tlsIndex = target->tlsIndex;
				data->addend = symValue + rel.addend_norel();

				((uint64_t *)rel.destination())[0] = reinterpret_cast<uintptr_t>(&__mlibcTlsdescDynamic);
				((uint64_t *)rel.destination())[1] = reinterpret_cast<uintptr_t>(data);
			}
		} break;
#endif
	default:
		mlibc::panicLogger() << "Unexpected relocation type "
				<< (void *) rel.type() << frg::endlog;
	}
}

void Loader::_processStaticRelocations(SharedObject *object) {
	frg::optional<uintptr_t> rela_offset;
	frg::optional<size_t> rela_length;

	frg::optional<uintptr_t> rel_offset;
	frg::optional<size_t> rel_length;

	frg::optional<uintptr_t> relr_offset;
	frg::optional<size_t> relr_length;

	for(size_t i = 0; object->dynamic[i].d_tag != DT_NULL; i++) {
		elf_dyn *dynamic = &object->dynamic[i];

		switch(dynamic->d_tag) {
		case DT_RELA:
			rela_offset = dynamic->d_un.d_ptr;
			break;
		case DT_RELASZ:
			rela_length = dynamic->d_un.d_val;
			break;
		case DT_RELAENT:
			__ensure(dynamic->d_un.d_val == sizeof(elf_rela));
			break;
		case DT_REL:
			rel_offset = dynamic->d_un.d_ptr;
			break;
		case DT_RELSZ:
			rel_length = dynamic->d_un.d_val;
			break;
		case DT_RELENT:
			__ensure(dynamic->d_un.d_val == sizeof(elf_rel));
			break;
		case DT_RELR:
			relr_offset = dynamic->d_un.d_ptr;
			break;
		case DT_RELRSZ:
			relr_length = dynamic->d_un.d_val;
			break;
		case DT_RELRENT:
			__ensure(dynamic->d_un.d_val == sizeof(elf_relr));
			break;
		}
	}

	if(rela_offset && rela_length) {
		__ensure(!rel_offset && !rel_length);

		for(size_t offset = 0; offset < *rela_length; offset += sizeof(elf_rela)) {
			auto reloc = (elf_rela *)(object->baseAddress + *rela_offset + offset);
			auto r = Relocation(object, reloc);

			_processRelocations(r);
		}
	}else if(rel_offset && rel_length) {
		__ensure(!rela_offset && !rela_length);

		for(size_t offset = 0; offset < *rel_length; offset += sizeof(elf_rel)) {
			auto reloc = (elf_rel *)(object->baseAddress + *rel_offset + offset);
			auto r = Relocation(object, reloc);

			_processRelocations(r);
		}
	}

	if(relr_offset && relr_length) {
		elf_addr *addr = nullptr;

		for(size_t offset = 0; offset < *relr_length; offset += sizeof(elf_relr)) {
			auto entry = *(elf_relr *)(object->baseAddress + *relr_offset + offset);

			// Even entry indicates the beginning address.
			if(!(entry & 1)) {
				addr = (elf_addr *)(object->baseAddress + entry);
				__ensure(addr);
				*addr++ += object->baseAddress;
			}else {
				// Odd entry indicates entry is a bitmap of the subsequent locations to be relocated.

				// The first bit of an entry is always a marker about whether the entry is an address or a bitmap,
				// discard it.
				entry >>= 1;

				for(int i = 0; entry; ++i) {
					if(entry & 1) {
						addr[i] += object->baseAddress;
					}
					entry >>= 1;
				}

				// Each entry describes at max 63 (on 64bit) or 31 (on 32bit) subsequent locations.
				addr += CHAR_BIT * sizeof(elf_relr) - 1;
			}
		}
	}
}

void Loader::_processLazyRelocations(SharedObject *object) {
	if(object->globalOffsetTable == nullptr) {
		__ensure(object->lazyRelocTableOffset == 0);
		return;
	}
	object->globalOffsetTable[1] = object;
	object->globalOffsetTable[2] = (void *)&pltRelocateStub;

	if(!object->lazyTableSize)
		return;

	// adjust the addresses of JUMP_SLOT relocations
	__ensure(object->lazyExplicitAddend.has_value());
	size_t rel_size = (*object->lazyExplicitAddend) ? sizeof(elf_rela) : sizeof(elf_rel);

	for(size_t offset = 0; offset < object->lazyTableSize; offset += rel_size) {
		elf_info type;
		elf_info symbol_index;

		uintptr_t rel_addr;
		uintptr_t addend [[maybe_unused]] = 0;

		if(*object->lazyExplicitAddend) {
			auto reloc = (elf_rela *)(object->baseAddress + object->lazyRelocTableOffset + offset);
			type = ELF_R_TYPE(reloc->r_info);
			symbol_index = ELF_R_SYM(reloc->r_info);
			rel_addr = object->baseAddress + reloc->r_offset;
			addend = reloc->r_addend;
		} else {
			auto reloc = (elf_rel *)(object->baseAddress + object->lazyRelocTableOffset + offset);
			type = ELF_R_TYPE(reloc->r_info);
			symbol_index = ELF_R_SYM(reloc->r_info);
			rel_addr = object->baseAddress + reloc->r_offset;
		}

		switch (type) {
		case R_JUMP_SLOT:
			if(eagerBinding) {
				auto [sym, ver] = object->getSymbolByIndex(symbol_index);
				auto p = Scope::resolveGlobalOrLocal(*globalScope, object->localScope, sym.getString(), object->objectRts, 0, ver);

				if(!p) {
					if(ELF_ST_BIND(sym.symbol()->st_info) != STB_WEAK)
						mlibc::panicLogger() << "rtld: Unresolved JUMP_SLOT symbol "
								<< sym.getString() << " in object " << object->name << frg::endlog;

					if(rtldConfig.debugVerbose)
						mlibc::infoLogger() << "rtld: Unresolved weak JUMP_SLOT symbol "
							<< sym.getString() << " in object " << object->name << frg::endlog;
					*((uintptr_t *)rel_addr) = 0;
				}else{
					*((uintptr_t *)rel_addr) = p->virtualAddress();
				}
			}else{
				*((uintptr_t *)rel_addr) += object->baseAddress;
			}
			break;
#if defined(__x86_64__)
		case R_X86_64_IRELATIVE: {
			auto ptr = object->baseAddress + addend;
			auto target = reinterpret_cast<uintptr_t (*)(void)>(ptr)();
			*((uintptr_t *)rel_addr) = target;
			break;
		}
#endif
// TODO: TLSDESC relocations aren't aarch64/x86_64 specific
#if defined(__aarch64__) || defined(__x86_64__)
		case R_TLSDESC: {
			size_t symValue = 0;
			SharedObject *target = nullptr;

			if (symbol_index) {
				auto [sym, ver] = object->getSymbolByIndex(symbol_index);
				auto p = Scope::resolveGlobalOrLocal(*globalScope, object->localScope, sym.getString(), object->objectRts, 0, ver);

				if (!p) {
					if (ELF_ST_BIND(sym.symbol()->st_info) != STB_WEAK) {
						mlibc::panicLogger() << "rtld: Unresolved TLSDESC for symbol "
							<< sym.getString() << " in object " << object->name << frg::endlog;
					}
					target = nullptr;
					symValue = 0;
				} else {
					target = p->object();
					if (p->symbol())
						symValue = p->symbol()->st_value;
				}
			} else {
				target = object;
			}

			if (!target) {
				((uint64_t *)rel_addr)[0] = reinterpret_cast<uintptr_t>(&__mlibcTlsdescStatic);
				((uint64_t *)rel_addr)[1] = 0;
			} else if (target->tlsModel == TlsModel::initial) {
				((uint64_t *)rel_addr)[0] = reinterpret_cast<uintptr_t>(&__mlibcTlsdescStatic);
				uint64_t value = symValue + target->tlsOffset + tlsOffsetFromTp + addend;
				((uint64_t *)rel_addr)[1] = value;
			} else {
				// TODO: We should free this when the DSO gets destroyed
				auto data = frg::construct<TlsdescData>(getAllocator());
				data->tlsIndex = target->tlsIndex;
				data->addend = symValue + addend;

				((uint64_t *)rel_addr)[0] = reinterpret_cast<uintptr_t>(&__mlibcTlsdescDynamic);
				((uint64_t *)rel_addr)[1] = reinterpret_cast<uintptr_t>(data);
			}
		} break;
#endif
		default:
			mlibc::panicLogger() << "unimplemented lazy relocation type " << type << frg::endlog;
			break;
		}
	}
}


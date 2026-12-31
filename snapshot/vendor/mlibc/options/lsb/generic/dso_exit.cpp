#include <stdlib.h>

#include <mlibc/file-io.hpp>
#include <mlibc/lock.hpp>
#include <mlibc/gultall-rtld.hpp>

namespace {

struct ExitHandler {
	void (*function)(void *);
	void *argument;
	void *dsoHandle;
	void *codePin;
	ExitHandler *next;
};

constinit FutexLock exitQueueLock;
ExitHandler *exitQueue;

ExitHandler *takeHandler(void *handle, bool all) {
	auto lock = frg::guard(&exitQueueLock);
	for (auto link = &exitQueue; *link; link = &(*link)->next) {
		auto handler = *link;
		if (all || handler->dsoHandle == handle) {
			*link = handler->next;
			return handler;
		}
	}
	return nullptr;
}

void finalize(void *handle, bool all) {
	while (auto handler = takeHandler(handle, all)) {
		handler->function(handler->argument);
#if defined(MLIBC_GULTALL) && !defined(MLIBC_STATIC_BUILD)
		__gultall_rtld_unpin(handler->codePin);
#endif
		free(handler);
	}
}

} // namespace

extern "C" int __cxa_atexit(void (*function)(void *), void *argument, void *handle) {
	auto handler = static_cast<ExitHandler *>(malloc(sizeof(ExitHandler)));
	if (!handler)
		return -1;
	*handler = {function, argument, handle, nullptr, nullptr};
#if defined(MLIBC_GULTALL) && !defined(MLIBC_STATIC_BUILD)
	if (!handle) {
		handler->codePin = __gultall_rtld_pin_address(reinterpret_cast<const void *>(function));
		if (mlibc::gultall_pin_refused(handler->codePin)) {
			free(handler);
			return -1;
		}
	}
#endif
	auto lock = frg::guard(&exitQueueLock);
	handler->next = exitQueue;
	exitQueue = handler;
	return 0;
}

extern "C" void __dlapi_exit();

extern "C" void __cxa_finalize(void *dso) {
	finalize(dso, !dso);
}

#if !defined(MLIBC_GULTALL) || defined(MLIBC_STATIC_BUILD)
extern "C" [[gnu::visibility("hidden")]] void *__dso_handle;

[[gnu::destructor]] void __mlibc_do_destructors() {
	__cxa_finalize(&__dso_handle);
}
#endif

void __mlibc_do_finalize() {
#if defined(MLIBC_GULTALL) && !defined(MLIBC_STATIC_BUILD)
	__gultall_rtld_begin_process_exit();
#endif
	mlibc::run_thread_local_destructors();
	// Process handlers can still use the live libc objects and standard streams.
	finalize(nullptr, false);
	__dlapi_exit();
	mlibc::flush_all_files();
}

// Production-backed host regression test for R41B-17:
// Directly compiles the shipping mlibc construct_public_file, fmemopen_mem_file,
// memstream_mem_file, and frg::vector::try_resize implementations against a
// fault-injecting MemoryAllocator and verifies both allocation boundaries,
// resource cleanup, non-publication on failure, and normal open/retry/close.

#include <algorithm>
#include <cassert>
#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fcntl.h>
#include <new>
#include <utility>

// Guard off mlibc internal headers so the production file-io.hpp,
// posix-file-io.hpp, and posix-file-io.cpp compile directly on the host
// against our fault-injecting MemoryAllocator.
#define MLIBC_FRIGG_ALLOC
#define MLIBC_LOCK_HPP
#define MLIBC_DEBUG_HPP
#define MLIBC_ALL_SYSDEPS
#define _MLIBC_INTERNAL_MBSTATE_H

#include <frg/allocation.hpp>
#include <frg/list.hpp>
#include <frg/span.hpp>
#include <frg/vector.hpp>

// Minimal ABI types expected by vendor/mlibc/options/ansi/include/mlibc/file-io.hpp
// and vendor/mlibc/options/posix/include/mlibc/posix-file-io.hpp.
struct __mlibc_file_base {
	char *__buffer_ptr;
	size_t __buffer_size;
	size_t __offset;
	size_t __io_offset;
	size_t __valid_limit;
	size_t __dirty_begin;
	size_t __dirty_end;
	char *__unget_ptr;
	int __io_mode;
	int __status_bits;
};

struct TestCookieFuncs {
	ssize_t (*read)(void *, char *, size_t);
	ssize_t (*write)(void *, const char *, size_t);
	int (*seek)(void *, off_t *, int);
	int (*close)(void *);
};
#define cookie_io_functions_t TestCookieFuncs

struct RecursiveFutexLock {
	void lock() {}
	void unlock() {}
	bool try_lock() { return true; }
};

struct FaultPool {
	size_t fail_on_call = 0; // 1-based; 0 = never fail
	size_t calls = 0;
	size_t live_allocs = 0;

	void reset(size_t fail_at = 0) {
		assert(live_allocs == 0);
		fail_on_call = fail_at;
		calls = 0;
	}

	void *allocate(size_t size) {
		++calls;
		if (fail_on_call && calls == fail_on_call)
			return nullptr;
		void *p = std::malloc(size ? size : 1);
		if (p)
			++live_allocs;
		return p;
	}

	void free(void *p) {
		if (!p)
			return;
		assert(live_allocs > 0);
		--live_allocs;
		std::free(p);
	}
};

static FaultPool g_pool;

struct MemoryAllocator {
	FaultPool *pool = &g_pool;

	void *allocate(size_t size) { return pool->allocate(size); }
	void free(void *p) { pool->free(p); }
	void deallocate(void *p, size_t) { pool->free(p); }
};

static MemoryAllocator g_alloc{&g_pool};

MemoryAllocator &getAllocator() {
	return g_alloc;
}

namespace frg {
struct endlog_t {};
inline constexpr endlog_t endlog{};
}

namespace mlibc {
struct NullLogger {
	template <typename T>
	NullLogger &operator<<(const T &) { return *this; }
};
inline NullLogger panicLogger() {
	std::abort();
}
} // namespace mlibc

// Include the actual production headers and implementation.
// Redirect FILE in posix-file-io.cpp's fdopen() to avoid colliding with host <stdio.h>.
#define FILE __mlibc_file_base
#define fdopen mlibc_test_fdopen

#include "../vendor/mlibc/options/ansi/include/mlibc/file-io.hpp"
#include "../vendor/mlibc/options/posix/include/mlibc/posix-file-io.hpp"
#include "../vendor/mlibc/options/posix/generic/posix-file-io.cpp"

#undef fdopen
#undef FILE

namespace mlibc {

static size_t g_registered_streams = 0;

abstract_file::abstract_file(void (*do_dispose)(abstract_file *))
: _type{stream_type::unknown}, _bufmode{buffer_mode::unknown}, _do_dispose{do_dispose} {
	__buffer_ptr = nullptr;
	__unget_ptr = nullptr;
	__buffer_size = 4096;
	__offset = 0;
	__io_offset = 0;
	__valid_limit = 0;
	__dirty_begin = 0;
	__dirty_end = 0;
	__io_mode = 0;
	__status_bits = 0;
}

abstract_file::~abstract_file() {
	if (_in_global_list)
		unlink_from_global_list();
}

void abstract_file::dispose() {
	if (_in_global_list)
		unlink_from_global_list();
	if (_do_dispose)
		_do_dispose(this);
}

void abstract_file::register_in_global_list() {
	assert(!_in_global_list);
	_in_global_list = true;
	++g_registered_streams;
}

void abstract_file::unlink_from_global_list() {
	if (!_in_global_list)
		return;
	assert(g_registered_streams > 0);
	--g_registered_streams;
	_in_global_list = false;
}

int abstract_file::flush() {
	return post_flush();
}

int abstract_file::post_flush() {
	return 0;
}

fd_file::fd_file(int fd, void (*do_dispose)(abstract_file *), bool force_unbuffered)
: abstract_file{do_dispose}, _fd{fd}, _force_unbuffered{force_unbuffered} {}
int fd_file::close() { return 0; }
int fd_file::reopen(const char *, const char *) { return ENOSYS; }
int fd_file::parse_modestring(const char *) { return O_RDWR; }
int fd_file::determine_type(stream_type *t) { *t = stream_type::file_like; return 0; }
int fd_file::determine_bufmode(buffer_mode *m) { *m = buffer_mode::no_buffer; return 0; }
int fd_file::io_read(char *, size_t, size_t *a) { *a = 0; return 0; }
int fd_file::io_write(const char *, size_t, size_t *a) { *a = 0; return 0; }
int fd_file::io_seek(off_t, int, off_t *o) { *o = 0; return 0; }

} // namespace mlibc

namespace {

mlibc::fmemopen_mem_file *prod_fmemopen(void *buf, size_t size, int flags) {
	auto *file = mlibc::construct_public_file<mlibc::fmemopen_mem_file>(
		buf, size, flags, mlibc::file_dispose_cb<mlibc::fmemopen_mem_file>);
	if (!file) {
		errno = ENOMEM;
		return nullptr;
	}
	return file;
}

mlibc::memstream_mem_file *prod_open_memstream(char **buf, size_t *sizeloc) {
	auto *file = mlibc::construct_public_file<mlibc::memstream_mem_file>(
		buf, sizeloc, O_RDWR, mlibc::file_dispose_cb<mlibc::memstream_mem_file>);
	if (!file) {
		errno = ENOMEM;
		return nullptr;
	}
	return file;
}

void test_fmemopen_allocation_boundaries() {
	const int wplus = O_RDWR | O_CREAT | O_TRUNC;

	// Boundary 1: FILE object allocation fails.
	g_pool.reset(1);
	errno = 0;
	assert(prod_fmemopen(nullptr, 32, wplus) == nullptr);
	assert(errno == ENOMEM);
	assert(g_pool.calls == 1);
	assert(g_pool.live_allocs == 0);
	assert(mlibc::g_registered_streams == 0);

	// Boundary 2: library-owned backing buffer allocation fails inside initialize().
	g_pool.reset(2);
	errno = 0;
	assert(prod_fmemopen(nullptr, 32, wplus) == nullptr);
	assert(errno == ENOMEM);
	assert(g_pool.calls == 2);
	assert(g_pool.live_allocs == 0);
	assert(mlibc::g_registered_streams == 0);

	// Retry after failure: normal open, write, seek, read, close, and disposal.
	g_pool.reset(0);
	auto *f = prod_fmemopen(nullptr, 32, wplus);
	assert(f != nullptr);
	assert(mlibc::g_registered_streams == 1);
	assert(g_pool.live_allocs == 2);

	size_t written = 0;
	assert(f->io_write("row-37", 6, &written) == 0 && written == 6);
	off_t pos = -1;
	assert(f->io_seek(0, SEEK_SET, &pos) == 0 && pos == 0);
	char out[16] = {};
	size_t got = 0;
	assert(f->io_read(out, sizeof(out), &got) == 0 && got == 6);
	assert(std::memcmp(out, "row-37", 6) == 0);

	assert(f->close() == 0);
	f->dispose();
	assert(mlibc::g_registered_streams == 0);
	assert(g_pool.live_allocs == 0);

	// Append mode with library-owned buffer: must not dereference null before alloc.
	g_pool.reset(2);
	errno = 0;
	assert(prod_fmemopen(nullptr, 16, O_RDWR | O_APPEND) == nullptr);
	assert(errno == ENOMEM);
	assert(g_pool.live_allocs == 0);
	assert(mlibc::g_registered_streams == 0);

	g_pool.reset(0);
	auto *fa = prod_fmemopen(nullptr, 16, O_RDWR | O_APPEND);
	assert(fa != nullptr);
	assert(fa->io_write("hi", 2, &written) == 0 && written == 2);
	assert(fa->close() == 0);
	fa->dispose();
	assert(mlibc::g_registered_streams == 0);
	assert(g_pool.live_allocs == 0);

	// Zero-size library-owned fmemopen succeeds with only FILE allocation and no UB.
	g_pool.reset(0);
	auto *fz = prod_fmemopen(nullptr, 0, wplus);
	assert(fz != nullptr);
	assert(g_pool.live_allocs == 1);
	assert(fz->io_write("x", 1, &written) == 0 && written == 0);
	assert(fz->io_read(out, sizeof(out), &got) == 0 && got == 0);
	assert(fz->close() == 0);
	fz->dispose();
	assert(mlibc::g_registered_streams == 0);
	assert(g_pool.live_allocs == 0);
}

void test_open_memstream_allocation_boundaries() {
	char *sentinel_buf = reinterpret_cast<char *>(0x1234);
	char *out_buf = sentinel_buf;
	size_t out_size = 999;

	// Boundary 1: FILE object allocation fails.
	g_pool.reset(1);
	errno = 0;
	assert(prod_open_memstream(&out_buf, &out_size) == nullptr);
	assert(errno == ENOMEM);
	assert(g_pool.calls == 1);
	assert(g_pool.live_allocs == 0);
	assert(mlibc::g_registered_streams == 0);
	assert(out_buf == sentinel_buf && out_size == 999);

	// Boundary 2: initial terminator vector allocation fails inside initialize().
	g_pool.reset(2);
	errno = 0;
	assert(prod_open_memstream(&out_buf, &out_size) == nullptr);
	assert(errno == ENOMEM);
	assert(g_pool.calls == 2);
	assert(g_pool.live_allocs == 0);
	assert(mlibc::g_registered_streams == 0);
	assert(out_buf == sentinel_buf && out_size == 999);

	// Retry after failure: normal open, write, growth failure, retry, and close.
	g_pool.reset(0);
	auto *ms = prod_open_memstream(&out_buf, &out_size);
	assert(ms != nullptr);
	assert(mlibc::g_registered_streams == 1);
	assert(g_pool.live_allocs == 2);

	// Inject failure on growth during io_write: must return ENOMEM cleanly.
	g_pool.fail_on_call = g_pool.calls + 1;
	size_t written = 0;
	assert(ms->io_write("cedar-41b", 9, &written) == ENOMEM);

	// Clear fault and retry write + close.
	g_pool.fail_on_call = 0;
	assert(ms->io_write("cedar-41b", 9, &written) == 0 && written == 9);
	assert(ms->close() == 0);
	ms->dispose();
	assert(mlibc::g_registered_streams == 0);
	assert(out_buf != nullptr && out_size == 9);
	assert(std::memcmp(out_buf, "cedar-41b", 10) == 0);
	g_pool.free(out_buf);
	assert(g_pool.live_allocs == 0);
}

void test_open_memstream_publish_length_and_extent() {
	// R41B-18: publish min(extent, pos) on flush and close while preserving
	// the underlying extent for subsequent seeks and writes.
	g_pool.reset(0);
	char *out_buf = nullptr;
	size_t out_size = 999;
	auto *ms = prod_open_memstream(&out_buf, &out_size);
	assert(ms != nullptr);

	size_t written = 0;
	off_t pos = -1;
	assert(ms->io_write("spruce", 6, &written) == 0 && written == 6);
	assert(ms->flush() == 0);
	assert(out_buf != nullptr && out_size == 6 && std::memcmp(out_buf, "spruce", 7) == 0);

	// Seek back 4 from end (to pos 2), overwrite 'X' (pos 3), flush.
	assert(ms->io_seek(-4, SEEK_END, &pos) == 0 && pos == 2);
	assert(ms->io_write("X", 1, &written) == 0 && written == 1);
	assert(ms->flush() == 0);
	assert(out_size == 3 && std::memcmp(out_buf, "spX", 4) == 0);

	// Querying position (as ftell does) must not clobber the published NUL.
	assert(ms->io_seek(0, SEEK_CUR, &pos) == 0 && pos == 3);
	assert(out_buf[3] == '\0');

	// Underlying extent (6) and trailing bytes remain available for later seeks.
	assert(ms->io_seek(0, SEEK_END, &pos) == 0 && pos == 6);
	assert(ms->flush() == 0);
	assert(out_size == 6 && std::memcmp(out_buf, "spXuce", 7) == 0);

	// Seeking to 3 and closing publishes length 3 and NUL-terminates at index 3.
	assert(ms->io_seek(3, SEEK_SET, &pos) == 0 && pos == 3);
	assert(ms->flush() == 0);
	assert(ms->close() == 0);
	ms->dispose();
	assert(out_size == 3 && std::memcmp(out_buf, "spX", 4) == 0);
	g_pool.free(out_buf);
	assert(g_pool.live_allocs == 0);

	// Seeking past the end does not extend the published length until a write occurs.
	out_buf = nullptr;
	out_size = 999;
	ms = prod_open_memstream(&out_buf, &out_size);
	assert(ms != nullptr);
	assert(ms->io_write("abc", 3, &written) == 0 && written == 3);
	assert(ms->io_seek(5, SEEK_SET, &pos) == 0 && pos == 5);
	assert(ms->flush() == 0);
	assert(out_size == 3 && std::memcmp(out_buf, "abc", 4) == 0);
	assert(ms->io_seek(0, SEEK_END, &pos) == 0 && pos == 3);
	assert(ms->io_seek(5, SEEK_SET, &pos) == 0 && pos == 5);
	assert(ms->io_write("Z", 1, &written) == 0 && written == 1);
	assert(ms->flush() == 0);
	assert(ms->close() == 0);
	ms->dispose();
	assert(out_size == 6 && std::memcmp(out_buf, "abc\0\0Z", 7) == 0);
	g_pool.free(out_buf);
	assert(g_pool.live_allocs == 0);

	// Flushing at a shorter prefix then editing past it restores the saved byte.
	out_buf = nullptr;
	out_size = 999;
	ms = prod_open_memstream(&out_buf, &out_size);
	assert(ms != nullptr);
	assert(ms->io_write("spruce", 6, &written) == 0 && written == 6);
	assert(ms->io_seek(2, SEEK_SET, &pos) == 0 && pos == 2);
	assert(ms->io_write("X", 1, &written) == 0 && written == 1);
	assert(ms->flush() == 0);
	assert(out_size == 3 && std::memcmp(out_buf, "spX", 4) == 0);
	assert(ms->io_seek(4, SEEK_SET, &pos) == 0 && pos == 4);
	assert(ms->io_write("Y", 1, &written) == 0 && written == 1);
	assert(ms->io_seek(0, SEEK_END, &pos) == 0 && pos == 6);
	assert(ms->flush() == 0);
	assert(ms->close() == 0);
	ms->dispose();
	assert(out_size == 6 && std::memcmp(out_buf, "spXuYe", 7) == 0);
	g_pool.free(out_buf);
	assert(g_pool.live_allocs == 0);
}

void test_open_memstream_negative_and_overflow_seeks() {
	// R41B-19: seeking before the start must fail with EINVAL and preserve position.
	g_pool.reset(0);
	char *out_buf = nullptr;
	size_t out_size = 999;
	auto *ms = prod_open_memstream(&out_buf, &out_size);
	assert(ms != nullptr);

	size_t written = 0;
	off_t pos = -1;
	assert(ms->io_write("abc", 3, &written) == 0 && written == 3);

	pos = 42;
	assert(ms->io_seek(-1, SEEK_SET, &pos) == EINVAL && pos == 42);
	assert(ms->io_seek(0, SEEK_CUR, &pos) == 0 && pos == 3);

	pos = 42;
	assert(ms->io_seek(-4, SEEK_CUR, &pos) == EINVAL && pos == 42);
	assert(ms->io_seek(0, SEEK_CUR, &pos) == 0 && pos == 3);

	pos = 42;
	assert(ms->io_seek(-4, SEEK_END, &pos) == EINVAL && pos == 42);
	assert(ms->io_seek(0, SEEK_CUR, &pos) == 0 && pos == 3);

	pos = 42;
	assert(ms->io_seek(INT64_MIN, SEEK_SET, &pos) == EINVAL && pos == 42);
	assert(ms->io_seek(0, SEEK_CUR, &pos) == 0 && pos == 3);

	pos = 42;
	assert(ms->io_seek(INT64_MAX, SEEK_CUR, &pos) == EOVERFLOW && pos == 42);
	assert(ms->io_seek(0, SEEK_CUR, &pos) == 0 && pos == 3);

	pos = 42;
	assert(ms->io_seek(INT64_MAX, SEEK_END, &pos) == EOVERFLOW && pos == 42);
	assert(ms->io_seek(0, SEEK_CUR, &pos) == 0 && pos == 3);

	pos = 42;
	assert(ms->io_seek(0, 99, &pos) == EINVAL && pos == 42);
	assert(ms->io_seek(0, SEEK_CUR, &pos) == 0 && pos == 3);

	// Subsequent write succeeds at preserved position 3.
	assert(ms->io_write("d", 1, &written) == 0 && written == 1);
	assert(ms->flush() == 0);
	assert(ms->close() == 0);
	ms->dispose();
	assert(out_size == 4 && std::memcmp(out_buf, "abcd", 5) == 0);
	g_pool.free(out_buf);
	assert(g_pool.live_allocs == 0);
}

void test_open_memstream_all_stream_flush_selection() {
	// R41B-20: open_memstream is an unbuffered output stream; its __io_mode
	// indicator must be set so all-stream flush filters select it on initial
	// flush, after writes, and after interior edits.
	g_pool.reset(0);
	char *out_buf = nullptr;
	size_t out_size = 999;
	auto *ms = prod_open_memstream(&out_buf, &out_size);
	assert(ms != nullptr);

	auto flush_if_output = [](mlibc::abstract_file *file) -> int {
		if (file->__dirty_begin == file->__dirty_end && !file->__io_mode)
			return 0;
		return file->flush();
	};

	// Selected immediately after open.
	assert(ms->__io_mode == 1);
	assert(flush_if_output(ms) == 0);
	assert(out_buf != nullptr && out_size == 0 && out_buf[0] == '\0');

	// Selected after unbuffered write and after interior edit.
	size_t written = 0;
	off_t pos = -1;
	assert(ms->io_write("willow", 6, &written) == 0 && written == 6);
	assert(flush_if_output(ms) == 0);
	assert(out_size == 6 && std::memcmp(out_buf, "willow", 7) == 0);

	assert(ms->io_seek(-4, SEEK_END, &pos) == 0 && pos == 2);
	assert(ms->io_write("x", 1, &written) == 0 && written == 1);
	assert(flush_if_output(ms) == 0);
	assert(out_size == 3 && std::memcmp(out_buf, "wix", 4) == 0);

	assert(ms->close() == 0);
	ms->dispose();
	assert(out_size == 3 && std::memcmp(out_buf, "wix", 4) == 0);
	g_pool.free(out_buf);
	assert(g_pool.live_allocs == 0);
}

} // namespace

int main() {
	test_fmemopen_allocation_boundaries();
	test_open_memstream_allocation_boundaries();
	test_open_memstream_publish_length_and_extent();
	test_open_memstream_negative_and_overflow_seeks();
	test_open_memstream_all_stream_flush_selection();
	std::puts("HOSTED MEMSTREAM PRODUCTION TESTS PASS");
	return 0;
}

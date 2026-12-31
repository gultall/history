#include <mlibc/all-sysdeps.hpp>
#include <mlibc/debug.hpp>
#include <mlibc/posix-file-io.hpp>

#include <errno.h>
#include <limits>
#include <stdlib.h>

namespace mlibc {

int mem_file::reopen(const char *, const char *) {
	mlibc::panicLogger() << "mlibc: freopen() on a mem_file stream is unimplemented!" << frg::endlog;
	return ENOSYS;
}

int mem_file::determine_type(stream_type *type) {
	*type = stream_type::file_like;
	return 0;
}

int mem_file::determine_bufmode(buffer_mode *mode) {
	*mode = buffer_mode::no_buffer;
	return 0;
}

memstream_mem_file::memstream_mem_file(char **ptr, size_t *sizeloc, int flags, void (*do_dispose)(abstract_file *))
: mem_file{flags, do_dispose}, _bufloc{ptr}, _sizeloc{sizeloc} {
	_orientation = stream_orientation::byte;
	__io_mode = 1;
}

int memstream_mem_file::initialize() {
	if (!_buf.try_resize(1, '\0'))
		return ENOMEM;
	return 0;
}

int memstream_mem_file::post_flush() {
	_update_ptrs();

	return 0;
}

int memstream_mem_file::close() {
	_update_ptrs();
	_has_saved = false;
	_buf.detach();

	return 0;
}

int memstream_mem_file::io_read(char *buffer, size_t max_size, size_t *actual_size) {
	if ((_pos >= 0 && _pos >= _max_size) || !max_size) {
		*actual_size = 0;
		return 0;
	}

	_restore_saved();
	size_t bytes_read = std::min(size_t(_max_size - _pos), max_size);
	memcpy(buffer, _buffer().data() + _pos, bytes_read);
	_pos += bytes_read;
	*actual_size = bytes_read;
	return 0;
}

int memstream_mem_file::io_write(const char *buffer, size_t max_size, size_t *actual_size) {
	if (_pos < 0)
		return EINVAL;
	_restore_saved();
	size_t end_pos;
	size_t needed;
	if (__builtin_add_overflow(static_cast<size_t>(_pos), max_size, &end_pos)
			|| end_pos > static_cast<size_t>(std::numeric_limits<off_t>::max())
			|| __builtin_add_overflow(end_pos, size_t{1}, &needed))
		return ENOMEM;
	if (needed > _buffer_size() && !_buf.try_resize(needed, '\0'))
		return ENOMEM;

	size_t bytes_write = std::min(static_cast<size_t>(_buffer_size() - _pos), max_size);
	if (bytes_write)
		memcpy(_buffer().data() + _pos, buffer, bytes_write);
	_pos = static_cast<off_t>(end_pos);
	*actual_size = max_size;

	return 0;
}

int memstream_mem_file::io_seek(off_t offset, int whence, off_t *new_offset) {
	off_t target = _pos;
	switch (whence) {
		case SEEK_SET:
			target = offset;
			break;
		case SEEK_CUR:
			if (__builtin_add_overflow(_pos, offset, &target))
				return EOVERFLOW;
			break;
		case SEEK_END: {
			off_t base = _buffer_size() ? static_cast<off_t>(_buffer_size() - 1) : 0;
			if (__builtin_add_overflow(base, offset, &target))
				return EOVERFLOW;
			break;
		}
		default:
			return EINVAL;
	}
	if (target < 0)
		return EINVAL;
	_pos = target;
	*new_offset = _pos;
	return 0;
}

void memstream_mem_file::_restore_saved() {
	if (_has_saved) {
		if (_saved_pos < _buf.size())
			_buf[_saved_pos] = _saved_char;
		_has_saved = false;
	}
}

void memstream_mem_file::_update_ptrs() {
	_restore_saved();
	size_t extent = _buf.size() ? _buf.size() - 1 : 0;
	size_t pos = _pos > 0 ? static_cast<size_t>(_pos) : 0;
	size_t published = std::min(extent, pos);
	if (published < extent) {
		_saved_pos = published;
		_saved_char = _buf[published];
		_has_saved = true;
		_buf[published] = '\0';
	}
	*_bufloc = _buf.data();
	*_sizeloc = published;
}

fmemopen_mem_file::fmemopen_mem_file(void *in_buf, size_t size, int flags, void (*do_dispose)(abstract_file *))
: mem_file{flags, do_dispose}, _inBuffer{in_buf}, _inBufferSize{size} { }

fmemopen_mem_file::~fmemopen_mem_file() {
	if (_needsDeallocation && _inBuffer) {
		getAllocator().free(_inBuffer);
		_inBuffer = nullptr;
		_needsDeallocation = false;
	}
}

int fmemopen_mem_file::initialize() {
	bool caller_supplied = (_inBuffer != nullptr);
	if (!caller_supplied && _inBufferSize > 0) {
		_inBuffer = getAllocator().allocate(_inBufferSize);
		if (!_inBuffer)
			return ENOMEM;
		_needsDeallocation = true;
	}

	if (_flags & O_APPEND) {
		// the initial seek-size for append is zero if buf was NULL, or the first '\0' found, or the size
		_max_size = (!caller_supplied) ? 0 : strnlen(reinterpret_cast<char *>(_inBuffer), _inBufferSize);
		_pos = _max_size;
	} else if ((_flags & O_WRONLY || _flags & O_RDWR) && _flags & O_CREAT && _flags & O_TRUNC) {
		// modes: "w", "w+"
		_max_size = 0;
	} else {
		_max_size = _inBufferSize;
	}

	return 0;
}

int fmemopen_mem_file::close() {
	if (_needsDeallocation) {
		getAllocator().free(_inBuffer);
		_inBuffer = nullptr;
		_needsDeallocation = false;
	}

	return 0;
}

int fmemopen_mem_file::io_read(char *buffer, size_t max_size, size_t *actual_size) {
	if ((_pos >= 0 && _pos >= _max_size) || !max_size) {
		*actual_size = 0;
		return 0;
	}

	size_t bytes_read = std::min(size_t(_max_size - _pos), max_size);
	memcpy(buffer, _buffer().data() + _pos, bytes_read);
	_pos += bytes_read;
	*actual_size = bytes_read;
	return 0;
}

int fmemopen_mem_file::io_write(const char *buffer, size_t max_size, size_t *actual_size) {
	off_t bytes_write = std::min(static_cast<size_t>(_buffer_size() - _pos), max_size);
	if (bytes_write)
		memcpy(_buffer().data() + _pos, buffer, bytes_write);
	_pos += bytes_write;
	*actual_size = bytes_write;

	if(_pos > _max_size) {
		_max_size = _pos;
	}

	// upon flushing, we need to put a null byte at the current position or at the end of the buffer
	size_t null = _pos;
	// a special case is if the mode is set to updating ('+'), then it always goes at the end
	if(null >= _buffer_size() || _flags & O_RDWR) {
		null = _buffer_size() - 1;
	}

	if(_buffer_size()) {
		_buffer()[null] = '\0';
	}

	return 0;
}

int fmemopen_mem_file::io_seek(off_t offset, int whence, off_t *new_offset) {
	switch (whence) {
		case SEEK_SET:
			if(offset < 0 || size_t(offset) > _buffer_size()) {
				return EINVAL;
			}
			_pos = offset;
			*new_offset = _pos;
			break;
		case SEEK_CUR:
			// seeking to negative positions or positions larger than the buffer is disallowed in fmemopen(3)
			if((_pos + offset) < 0 || size_t(_pos + offset) > _buffer_size()) {
				return EINVAL;
			}
			_pos += offset;
			*new_offset = _pos;
			break;
		case SEEK_END:
			if((_max_size + offset) < 0 || size_t(_max_size + offset) > _buffer_size()) {
				return EINVAL;
			}
			_pos = _max_size + offset;
			*new_offset = _pos;
			break;
		default:
			return EINVAL;
	}
	return 0;
}

int cookie_file::close() {
	if(!_funcs.close) {
		return 0;
	}

	return _funcs.close(_cookie);
}

int cookie_file::reopen(const char *, const char *) {
	mlibc::panicLogger() << "mlibc: freopen() on a cookie_file stream is unimplemented!" << frg::endlog;
	return ENOSYS;
}

int cookie_file::determine_type(stream_type *type) {
	*type = stream_type::file_like;
	return 0;
}

int cookie_file::determine_bufmode(buffer_mode *mode) {
	*mode = buffer_mode::no_buffer;
	return 0;
}

int cookie_file::io_read(char *buffer, size_t max_size, size_t *actual_size) {
	if(!_funcs.read) {
		return EOF;
	}

	ssize_t result = _funcs.read(_cookie, buffer, max_size);
	if (result < 0)
		return errno > 0 ? errno : EIO;
	if (static_cast<size_t>(result) > max_size)
		return EIO;
	*actual_size = static_cast<size_t>(result);
	return 0;
}

int cookie_file::io_write(const char *buffer, size_t max_size, size_t *actual_size) {
	if(!_funcs.write) {
		return 0;
	}

	ssize_t result = _funcs.write(_cookie, buffer, max_size);
	if (result < 0)
		return errno > 0 ? errno : EIO;
	if (static_cast<size_t>(result) > max_size)
		return EIO;
	*actual_size = static_cast<size_t>(result);
	return 0;
}

int cookie_file::io_seek(off_t offset, int whence, off_t *new_offset) {
	if(!_funcs.seek) {
		return ENOTSUP;
	}

	*new_offset = offset;

	return _funcs.seek(_cookie, new_offset, whence);
}

} // namespace mlibc

FILE *fdopen(int fd, const char *mode) {
	int flags = mlibc::fd_file::parse_modestring(mode);

	flags &= ~O_TRUNC; // 'w' should not truncate the file

	if (flags & O_APPEND) {
		int cur_flags = fcntl(fd, F_GETFL, 0);
		if (cur_flags < 0) {
			errno = EINVAL;
			return nullptr;
		} else if (!(cur_flags & O_APPEND)) {
			if (fcntl(fd, F_SETFL, cur_flags | O_APPEND)) {
				errno = EINVAL;
				return nullptr;
			}
		}
	}

	if (flags & O_CLOEXEC) {
		if (fcntl(fd, F_SETFD, FD_CLOEXEC)) {
			errno = EINVAL;
			return nullptr;
		}
	}

	// TODO: We may need to activate line buffered mode for terminals.

	auto file = mlibc::construct_public_file<mlibc::fd_file>(fd,
			mlibc::file_dispose_cb<mlibc::fd_file>);
	if (!file) {
		errno = ENOMEM;
		return nullptr;
	}
	return file;
}

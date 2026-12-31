#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
#include <fcntl.h>
#include <spawn.h>
#include <string.h>
#include <sys/wait.h>

#include <bits/ensure.h>
#include <mlibc-config.h>
#include <mlibc/all-sysdeps.hpp>
#include <mlibc/debug.hpp>
#include <mlibc/file-io.hpp>
#include <mlibc/lock.hpp>
#include <mlibc/posix-file-io.hpp>

struct popen_file;
static FutexLock popen_lock;
static popen_file *active_streams;

struct popen_file : mlibc::fd_file {
	popen_file(int fd, void (*do_dispose)(abstract_file *) = nullptr)
		: fd_file(fd, do_dispose) {}

	pid_t get_popen_pid() {
		return _popen_pid;
	}

	void set_popen_pid(pid_t new_pid) {
		_popen_pid = new_pid;
	}

	int close() override {
		if constexpr (mlibc::IsImplemented<SpawnNative>) {
			frg::unique_lock lock{popen_lock};
			popen_file **link = &active_streams;
			while (*link && *link != this)
				link = &(*link)->next;
			if (*link)
				*link = next;
			return fd_file::close();
		}
		return fd_file::close();
	}
	popen_file *next = nullptr;

private:
	// Underlying PID in case of popen()
	pid_t _popen_pid;
};

FILE *fmemopen(void *buf, size_t size, const char *__restrict mode) {
	int flags = mlibc::fd_file::parse_modestring(mode);

	auto file = mlibc::construct_public_file<mlibc::fmemopen_mem_file>(buf, size, flags,
		mlibc::file_dispose_cb<mlibc::fmemopen_mem_file>);
	if (!file) {
		errno = ENOMEM;
		return nullptr;
	}
	return file;
}

int pclose(FILE *stream) {
	MLIBC_CHECK_OR_ENOSYS(mlibc::IsImplemented<Waitpid>, -1);

	auto file = static_cast<popen_file *>(stream);

	int status;
	pid_t pid = file->get_popen_pid();

	int close_error = fclose(file) == EOF ? errno : 0;

	if (int e = mlibc::sysdep_or_panic<Waitpid>(pid, &status, 0, nullptr, &pid); e || close_error) {
	    errno = e ? e : close_error;
	    return -1;
	}

	return status;
}

static FILE *popen_spawn(const char *command, const char *mode) {
	if (!command || !mode || (mode[0] != 'r' && mode[0] != 'w') ||
			(mode[1] && strcmp(mode + 1, "e") != 0)) {
		errno = EINVAL;
		return nullptr;
	}
	void *memory = getAllocator().allocate(sizeof(popen_file));
	if (!memory) {
		errno = ENOMEM;
		return nullptr;
	}
	int ends[2];
	if (pipe2(ends, O_CLOEXEC)) {
		getAllocator().deallocate(memory, sizeof(popen_file));
		return nullptr;
	}
	int writing = mode[0] == 'w';
	int parent = ends[writing];
	int child_end = ends[!writing];
	int target = writing ? STDIN_FILENO : STDOUT_FILENO;
	frg::unique_lock lock{popen_lock};
	posix_spawn_file_actions_t actions{};
	int e = posix_spawn_file_actions_init(&actions);
	for (auto stream = active_streams; stream && !e; stream = stream->next)
		e = posix_spawn_file_actions_addclose(&actions, stream->fd());
	if (!e)
		e = posix_spawn_file_actions_addclose(&actions, parent);
	if (!e)
		e = posix_spawn_file_actions_adddup2(&actions, child_end, target);
	if (!e && child_end != target)
		e = posix_spawn_file_actions_addclose(&actions, child_end);
	char *const args[] = {const_cast<char *>("shell"), const_cast<char *>("-c"),
		const_cast<char *>(command), nullptr};
	pid_t pid;
	if (!e)
		e = posix_spawn(&pid, "/bin/shell", &actions, nullptr, args, environ);
	posix_spawn_file_actions_destroy(&actions);
	close(child_end);
	if (e) {
		close(parent);
		getAllocator().deallocate(memory, sizeof(popen_file));
		errno = e;
		return nullptr;
	}
	if (!mode[1])
		fcntl(parent, F_SETFD, 0);
	auto file = new (memory) popen_file(parent, mlibc::file_dispose_cb<popen_file>);
	file->set_popen_pid(pid);
	file->next = active_streams;
	active_streams = file;
	file->register_in_global_list();
	return file;
}

FILE *popen(const char *command, const char *typestr) {
	if constexpr (mlibc::IsImplemented<SpawnNative>)
		return popen_spawn(command, typestr);
	bool is_write;
	pid_t child;
	FILE *ret = nullptr;

	MLIBC_CHECK_OR_ENOSYS(mlibc::IsImplemented<Fork> && mlibc::IsImplemented<Dup2> && mlibc::IsImplemented<Execve> &&
			mlibc::IsImplemented<Sigprocmask> && mlibc::IsImplemented<Sigaction> && mlibc::IsImplemented<Pipe>, nullptr);

	if (typestr == nullptr) {
		errno = EINVAL;
		return nullptr;
	}

	if (strstr(typestr, "w") != nullptr) {
		is_write = true;
	} else if (strstr(typestr, "r") != nullptr) {
		is_write = false;
	} else {
		errno = EINVAL;
		return nullptr;
	}

	bool cloexec = false;
	if (strstr(typestr, "e") != nullptr) {
		// Set FD_CLOEXEC on the new file descriptor
		cloexec = true;
	}

	int fds[2];
	if (int e = mlibc::sysdep_or_panic<Pipe>(fds, 0)) {
		errno = e;
		return nullptr;
	}

	struct sigaction new_sa, old_int, old_quit;
	sigset_t new_mask, old_mask;

	new_sa.sa_handler = SIG_IGN;
	new_sa.sa_flags = 0;
	sigemptyset(&new_sa.sa_mask);
	mlibc::sysdep_or_panic<Sigaction>(SIGINT, &new_sa, &old_int);
	mlibc::sysdep_or_panic<Sigaction>(SIGQUIT, &new_sa, &old_quit);

	sigemptyset(&new_mask);
	sigaddset(&new_mask, SIGCHLD);
	mlibc::sysdep_or_panic<Sigprocmask>(SIG_BLOCK, &new_mask, &old_mask);

	int parent_end = is_write ? 1 : 0;
	int child_end = is_write ? 0 : 1;

	if (int e = mlibc::sysdep_or_panic<Fork>(&child)) {
		errno = e;
		mlibc::sysdep<Close>(fds[0]);
		mlibc::sysdep<Close>(fds[1]);
	} else if (!child) {
		// update the cached TID in the TCB
		auto self = mlibc::get_current_tcb();
		__atomic_store_n(&self->tid, mlibc::refetch_tid(), __ATOMIC_RELAXED);

		// For the child
		mlibc::sysdep_or_panic<Sigaction>(SIGINT, &old_int, nullptr);
		mlibc::sysdep_or_panic<Sigaction>(SIGQUIT, &old_quit, nullptr);
		mlibc::sysdep_or_panic<Sigprocmask>(SIG_SETMASK, &old_mask, nullptr);

		mlibc::sysdep<Close>(fds[parent_end]);

		if (mlibc::sysdep_or_panic<Dup2>(fds[child_end], 0, is_write ? 0 : 1)) {
			__ensure(!"sys_dup2() failed in popen()");
		}
		mlibc::sysdep<Close>(fds[child_end]);

		const char *args[] = {
			"sh", "-c", command, nullptr
		};

		mlibc::sysdep_or_panic<Execve>("/bin/sh", const_cast<char **>(args), environ);
		_Exit(127);
	} else {
		// For the parent
		mlibc::sysdep<Close>(fds[child_end]);

		ret = frg::construct<popen_file>(
			getAllocator(),
			fds[parent_end],
			mlibc::file_dispose_cb<popen_file>
		);
		__ensure(ret);

		auto file = static_cast<popen_file *>(ret);

		file->set_popen_pid(child);

		if (cloexec == true) {
			fcntl(file->fd(), F_SETFD, FD_CLOEXEC);
		}
		file->register_in_global_list();
	}

	mlibc::sysdep_or_panic<Sigaction>(SIGINT, &old_int, nullptr);
	mlibc::sysdep_or_panic<Sigaction>(SIGQUIT, &old_quit, nullptr);
	mlibc::sysdep_or_panic<Sigprocmask>(SIG_SETMASK, &old_mask, nullptr);

	return ret;
}

FILE *open_memstream(char **buf, size_t *sizeloc) {
	auto file = mlibc::construct_public_file<mlibc::memstream_mem_file>(buf, sizeloc, O_RDWR,
			mlibc::file_dispose_cb<mlibc::memstream_mem_file>);
	if (!file) {
		errno = ENOMEM;
		return nullptr;
	}
	return file;
}

int fseeko(FILE *file_base, off_t offset, int whence) {
	auto file = static_cast<mlibc::abstract_file *>(file_base);
	if(int e = file->seek(offset, whence); e) {
		errno = e;
		return -1;
	}
	return 0;
}

#if __MLIBC_LINUX_OPTION
[[gnu::alias("fseeko")]] int fseeko64(FILE *file_base, off64_t offset, int whence);
#endif /* !__MLIBC_LINUX_OPTION */

off_t ftello(FILE *file_base) {
	auto file = static_cast<mlibc::abstract_file *>(file_base);
	off_t current_offset;
	if(int e = file->tell(&current_offset); e) {
		errno = e;
		return -1;
	}
	return current_offset;
}

#if __MLIBC_LINUX_OPTION
[[gnu::alias("ftello")]] off64_t ftello64(FILE *file_base);
#endif /* !__MLIBC_LINUX_OPTION */

int dprintf(int fd, const char *format, ...) {
	va_list args;
	va_start(args, format);
	int result = vdprintf(fd, format, args);
	va_end(args);
	return result;
}

int vdprintf(int fd, const char *format, __builtin_va_list args) {
	mlibc::fd_file file{fd};
	int ret = vfprintf(&file, format, args);
	if (ret < 0) {
		int saved_errno = errno;
		file.purge();
		errno = saved_errno;
		return ret;
	}
	if (int e = file.flush(); e) {
		file.purge();
		errno = e > 0 ? e : EIO;
		return -1;
	}
	return ret;
}

char *fgetln(FILE *, size_t *) {
	__ensure(!"Not implemented");
	__builtin_unreachable();
}

char *tempnam(const char *, const char *) {
	__ensure(!"Not implemented");
	__builtin_unreachable();
}

FILE *fopencookie(void *cookie, const char *__restrict mode, cookie_io_functions_t funcs) {
	int flags = mlibc::fd_file::parse_modestring(mode);

	auto file = mlibc::construct_public_file<mlibc::cookie_file>(cookie, flags, funcs,
		mlibc::file_dispose_cb<mlibc::cookie_file>);
	if (!file) {
		errno = ENOMEM;
		return nullptr;
	}
	return file;
}

int renameat(int olddirfd, const char *old_path, int newdirfd, const char *new_path) {
	if(int e = mlibc::sysdep_or_enosys<Renameat>(olddirfd, old_path, newdirfd, new_path); e) {
		errno = e;
		return -1;
	}
	return 0;
}

#if __MLIBC_LINUX_OPTION
int renameat2(int olddirfd, const char *oldpath, int newdirfd, const char *newpath, unsigned int flags) {
	if(int e = mlibc::sysdep_or_enosys<Renameat2>(olddirfd, oldpath, newdirfd, newpath, flags); e) {
		// renameat2() with flags == 0 is equivalent to POSIX renameat()
		if (e == ENOSYS && flags == 0)
			return renameat(olddirfd, oldpath, newdirfd, newpath);

		errno = e;
		return -1;
	}
	return 0;
}
#endif

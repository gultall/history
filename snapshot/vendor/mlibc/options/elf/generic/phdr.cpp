#include <errno.h>
#include <link.h>

#if defined(MLIBC_GULTALL) && !defined(MLIBC_STATIC_BUILD)
extern "C" int __dlapi_iterate_phdr(int (*)(struct dl_phdr_info*, size_t, void*), void *, int *);
#else
extern "C" int __dlapi_iterate_phdr(int (*)(struct dl_phdr_info*, size_t, void*), void *);
#endif

int dl_iterate_phdr(int (*callback)(struct dl_phdr_info*, size_t, void*), void *data) {
#if defined(MLIBC_GULTALL) && !defined(MLIBC_STATIC_BUILD)
	int error = 0;
	int result = __dlapi_iterate_phdr(callback, data, &error);
	if (error) {
		errno = error;
		return -1;
	}
	return result;
#else
	return __dlapi_iterate_phdr(callback, data);
#endif
}

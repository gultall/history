/* Freestanding FreeType runtime declarations for the x86-64 SysV user ABI. */
#ifndef FTSTDLIB_H_
#define FTSTDLIB_H_

#include <limits.h>
#include <stddef.h>
#include <stdarg.h>

#define ft_ptrdiff_t ptrdiff_t
#define FT_CHAR_BIT CHAR_BIT
#define FT_USHORT_MAX USHRT_MAX
#define FT_INT_MAX INT_MAX
#define FT_INT_MIN INT_MIN
#define FT_UINT_MAX UINT_MAX
#define FT_LONG_MIN LONG_MIN
#define FT_LONG_MAX LONG_MAX
#define FT_ULONG_MAX ULONG_MAX
#define FT_LLONG_MAX LLONG_MAX
#define FT_LLONG_MIN LLONG_MIN
#define FT_ULLONG_MAX ULLONG_MAX

void *memcpy(void *, const void *, size_t);
void *memset(void *, int, size_t);
void *memmove(void *, const void *, size_t);
int memcmp(const void *, const void *, size_t);
size_t gultall_ft_strlen(const char *);
int gultall_ft_strcmp(const char *, const char *);
int gultall_ft_strncmp(const char *, const char *, size_t);
const char *gultall_ft_strstr(const char *, const char *);
void gultall_ft_sort(void *, size_t, size_t, int (*)(const void *, const void *));

#define ft_memcmp memcmp
#define ft_memcpy memcpy
#define ft_memmove memmove
#define ft_memset memset
#define ft_strlen gultall_ft_strlen
#define ft_strcmp gultall_ft_strcmp
#define ft_strncmp gultall_ft_strncmp
#define ft_strstr gultall_ft_strstr
#define ft_qsort gultall_ft_sort

typedef unsigned long ft_jmp_buf[8];
__attribute__((returns_twice)) int gultall_ft_setjmp(volatile unsigned long *);
_Noreturn void gultall_ft_longjmp(ft_jmp_buf, int);
#define ft_setjmp gultall_ft_setjmp
#define ft_longjmp gultall_ft_longjmp

#endif

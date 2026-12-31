#include "mlibc-asm/helpers.h"

PROC_START(_start)
.cfi_undefined rip
#ifdef MLIBC_GULTALL_SHARED_RTLD
	mov %rsp, %rdi
#endif
	call relocateSelf

	mov %rsp, %rdi
	call interpreterMain

#ifdef MLIBC_GULTALL_SHARED_RTLD
	xor %edx, %edx
#endif
	jmp *%rax
PROC_END(_start)

GNU_STACK_NOTE()


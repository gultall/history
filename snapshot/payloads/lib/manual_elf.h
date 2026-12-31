#ifndef GULTALL_MANUAL_ELF_H
#define GULTALL_MANUAL_ELF_H
#include "../user_memory.h"
/* Positional reader returns a committed prefix, zero EOF, or native error.
 * No snapshot guarantee: all offsets are checked against the observed size.
 * 0: valid ELF without documentation; 1: owned bundle; negative: native error
 * (-8 malformed ELF, -12 allocation failure). Every scratch buffer is released.
 * `recognized` separates malformed selected metadata from non-ELF PATH entries. */
typedef int64_t (*manual_read_at)(void *,void *,uint64_t,uint64_t);
int64_t manual_elf(manual_read_at,void *,uint64_t,user_buffer *,bool *recognized);
#endif

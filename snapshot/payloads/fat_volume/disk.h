#ifndef GULTALL_FAT_VOLUME_DISK_H
#define GULTALL_FAT_VOLUME_DISK_H

#include "../lib/gultall.h"
#include "ff.h"
#include <stdbool.h>

enum {
    FAT_PAGE_BYTES = GULTALL_VOLUME_SECTOR_MAX_BYTES,
    FAT_LOCAL_TRANSFER = 32768,
    FAT_MESSAGE_BYTES = GULTALL_VOLUME_MESSAGE_BYTES,
};

int64_t volume_call(uint64_t op, uint64_t cursor, void *buffer, size_t bytes);
bool volume_geometry(void);
#ifdef GULTALL_M45A_FS_TESTS
bool volume_isolation_check(void);
#endif
bool volume_readonly(void);
DWORD volume_pack_time(int64_t seconds);
int64_t volume_unpack_time(WORD date, WORD time);
void *volume_allocate(size_t bytes);
void volume_free(void *block);

#endif

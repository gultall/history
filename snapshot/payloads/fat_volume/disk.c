// FatFs accesses only the partition capability bound to this process.
#include "disk.h"
#include "diskio.h"
#include "string.h"

static uint64_t blocks;
static WORD sector_bytes;
static bool readonly;

int64_t volume_call(uint64_t op, uint64_t cursor, void *buffer, size_t bytes) {
    gultall_disk_request request = {
        .size = sizeof request, .version = 1, .cursor = cursor,
        .buffer = (uintptr_t)buffer, .length = bytes,
    };
    return gultall_disk_ioctl(0, op, &request);
}

bool volume_geometry(void) {
    uint64_t geometry[3];
    if (volume_call(GULTALL_VOLUME_GEOMETRY, 0, geometry, sizeof geometry) != 0 ||
        geometry[0] == 0 || geometry[1] < FF_MIN_SS || geometry[1] > FF_MAX_SS ||
        (geometry[1] & (geometry[1] - 1)) != 0 || geometry[2] > 1)
        return false;
    blocks = geometry[0];
    sector_bytes = (WORD)geometry[1];
    readonly = geometry[2] != 0;
    return true;
}

#ifdef GULTALL_M45A_FS_TESTS
bool volume_isolation_check(void) {
    static BYTE scratch[FAT_PAGE_BYTES];
    static const char root[] = "/";
    const gultall_fs_open_desc open = {
        .size = sizeof open, .version = 1, .flags = GULTALL_FS_DIRECTORY,
        .rights = GULTALL_FS_ENUMERATE, .path = (uintptr_t)root, .path_bytes = 1,
    };
    return gultall_fs_open((uintptr_t)&open) == -22 &&
           volume_call(GULTALL_VOLUME_RECEIVE, 0, scratch, FAT_PAGE_BYTES) == -22 &&
           volume_call(GULTALL_VOLUME_RECEIVE, 0, scratch, GULTALL_VOLUME_MESSAGE_BYTES - 1) == -22 &&
           volume_call(GULTALL_VOLUME_RECEIVE, 0, scratch, GULTALL_VOLUME_MESSAGE_BYTES + 1) == -22 &&
           volume_call(GULTALL_VOLUME_REPLY, 0, scratch, 0) == -22 &&
           volume_call(GULTALL_VOLUME_REPLY, 0, scratch, GULTALL_VOLUME_REPLY_MIN_BYTES - 1) == -22 &&
           volume_call(GULTALL_VOLUME_REPLY, 0, scratch, GULTALL_VOLUME_MESSAGE_BYTES + 1) == -22 &&
           volume_call(GULTALL_VOLUME_READ, 0, scratch, 0) == -22 &&
           volume_call(GULTALL_VOLUME_READ, 0, scratch, GULTALL_VOLUME_SECTOR_MAX_BYTES + sector_bytes) == -22 &&
           volume_call(GULTALL_VOLUME_WRITE, 0, scratch, 0) == -22 &&
           volume_call(GULTALL_VOLUME_WRITE, 0, scratch, GULTALL_VOLUME_SECTOR_MAX_BYTES + sector_bytes) == -22 &&
           volume_call(GULTALL_VOLUME_READ, blocks, scratch, sector_bytes) == -22 &&
           volume_call(GULTALL_VOLUME_WRITE, blocks, scratch, sector_bytes) == (readonly ? -30 : -22) &&
           (!readonly || volume_call(GULTALL_VOLUME_WRITE, 0, scratch, sector_bytes) == -30);
}
#endif

bool volume_readonly(void) {
    return readonly;
}

DSTATUS disk_status(BYTE drive) {
    if (drive != 0 || sector_bytes == 0) return STA_NOINIT;
    return readonly ? STA_PROTECT : 0;
}

DSTATUS disk_initialize(BYTE drive) {
    return disk_status(drive);
}

static DRESULT transfer(BYTE drive, BYTE *data, LBA_t sector, UINT count, uint64_t op) {
    if (disk_status(drive) & STA_NOINIT) return RES_NOTRDY;
    if (count == 0 || sector >= blocks || count > blocks - sector) return RES_PARERR;
    const UINT maximum = FAT_PAGE_BYTES / sector_bytes;
    while (count != 0) {
        const UINT chunk = count < maximum ? count : maximum;
        const size_t bytes = (size_t)chunk * sector_bytes;
        if (volume_call(op, sector, data, bytes) != (int64_t)bytes) return RES_ERROR;
        sector += chunk;
        data += bytes;
        count -= chunk;
    }
    return RES_OK;
}

DRESULT disk_read(BYTE drive, BYTE *data, LBA_t sector, UINT count) {
    return transfer(drive, data, sector, count, GULTALL_VOLUME_READ);
}

DRESULT disk_write(BYTE drive, const BYTE *data, LBA_t sector, UINT count) {
    if (readonly) return RES_WRPRT;
    return transfer(drive, (BYTE *)data, sector, count, GULTALL_VOLUME_WRITE);
}

DRESULT disk_ioctl(BYTE drive, BYTE op, void *out) {
    if (disk_status(drive) & STA_NOINIT) return RES_NOTRDY;
    switch (op) {
    case CTRL_SYNC:
        return readonly || volume_call(GULTALL_VOLUME_FLUSH, 0, NULL, 0) == 0
            ? RES_OK : RES_ERROR;
    case GET_SECTOR_SIZE:
        memcpy(out, &sector_bytes, sizeof sector_bytes);
        return RES_OK;
    case GET_SECTOR_COUNT:
        memcpy(out, &blocks, sizeof blocks);
        return RES_OK;
    default:
        return RES_PARERR;
    }
}

typedef union {
    size_t mapped;
    max_align_t alignment;
} Header;

void *volume_allocate(size_t bytes) {
    if (bytes > SIZE_MAX - sizeof(Header) - (FAT_PAGE_BYTES - 1)) return NULL;
    size_t mapped = (bytes + sizeof(Header) + FAT_PAGE_BYTES - 1) &
                    ~(size_t)(FAT_PAGE_BYTES - 1);
    int64_t address = gultall_allocate(0, mapped, 3);
    if (address < 0) return NULL;
    Header *header = (Header *)(uintptr_t)address;
    header->mapped = mapped;
    return header + 1;
}

void volume_free(void *block) {
    if (block == NULL) return;
    Header *header = (Header *)block - 1;
    (void)gultall_release((uintptr_t)header, header->mapped);
}

void *ff_memalloc(UINT bytes) { return volume_allocate(bytes); }
void ff_memfree(void *block) { volume_free(block); }

static bool leap(unsigned year) {
    return year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
}

static unsigned month_days(unsigned year, unsigned month) {
    static const unsigned days[] = {31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31};
    return days[month - 1] + (month == 2 && leap(year));
}

DWORD volume_pack_time(int64_t seconds) {
    // FAT has no zone field. Use UTC and clamp to the on-disk year range.
    if (seconds < 315532800) seconds = 315532800;
    if (seconds > 4354819198) seconds = 4354819198;
    unsigned days = (unsigned)(seconds / 86400);
    unsigned year = 1970;
    while (days >= 365u + leap(year)) {
        days -= 365u + leap(year);
        year++;
    }
    unsigned month = 1;
    while (days >= month_days(year, month)) {
        days -= month_days(year, month);
        month++;
    }
    unsigned clock = (unsigned)(seconds % 86400);
    return ((year - 1980) << 25) | (month << 21) | ((days + 1) << 16) |
           ((clock / 3600) << 11) | ((clock / 60 % 60) << 5) | (clock % 60 / 2);
}

int64_t volume_unpack_time(WORD date, WORD time) {
    unsigned year = 1980u + (date >> 9);
    unsigned month = (date >> 5) & 15u;
    unsigned day = date & 31u;
    unsigned hour = time >> 11;
    unsigned minute = (time >> 5) & 63u;
    unsigned seconds = (time & 31u) * 2;
    if (month == 0 || month > 12 || day == 0 || day > month_days(year, month) ||
        hour >= 24 || minute >= 60 || seconds >= 60)
        return 0;
    unsigned days = day - 1;
    for (unsigned y = 1970; y < year; y++) days += 365u + leap(y);
    for (unsigned m = 1; m < month; m++) days += month_days(year, m);
    return (int64_t)days * 86400 + hour * 3600 + minute * 60 + seconds;
}

DWORD get_fattime(void) {
    return volume_pack_time(gultall_wall_time());
}

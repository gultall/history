#ifndef FS_SUPPORT_H
#define FS_SUPPORT_H
#include "support.h"
#define PTR(x) ((uint64_t)(x))
static inline int64_t control(uint64_t command, uint64_t value) { return gultall_raw(0x14a,command,value,0); }
static inline int64_t path_call(uint64_t call, const char *path, uint64_t len, uint64_t flags) {
    gultall_fs_path_desc d={40,1,flags,PTR(path),len};
    if (call==28) return gultall_fs_mkdir(PTR(&d));
    if (call==34) return gultall_fs_remove(PTR(&d));
    return gultall_fs_chdir(PTR(&d));
}
#define PATH(n,s,f) path_call(n,s,sizeof(s)-1,f)
static inline int64_t open_file(const char *path, uint64_t len, uint64_t flags, uint64_t rights) {
    gultall_fs_open_desc d={48,1,flags,PTR(path),len,rights}; return gultall_fs_open(PTR(&d));
}
#define OPEN(s,f,r) open_file(s,sizeof(s)-1,f,r)
#define REPORT(s) check(gultall_console_write(PTR(s),sizeof(s)-1)==sizeof(s)-1)
#endif

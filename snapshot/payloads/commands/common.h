#ifndef GULTALL_COMMANDS_H
#define GULTALL_COMMANDS_H
#include "../user_log.h"
#include "error_text.h"
#ifdef GULTALL_GENERATED_COMMAND
#include "../lib/command.h"
extern command_result native_command_result;
/* Native entry construction/output errors use the utility's error status.
 * Invalid invocations remain 2; the parser library retains its own 0/1/2 API. */
#ifndef GULTALL_COMMAND_FAILURE_STATUS
#define GULTALL_COMMAND_FAILURE_STATUS 1
#endif
const int command_failure_status=GULTALL_COMMAND_FAILURE_STATUS;
#endif
#define PTR(x) ((uint64_t)(x))
void *memcpy(void *,const void *,__SIZE_TYPE__);
void *memset(void *,int,__SIZE_TYPE__);
static user_log output;
static bool output_failed;
static inline bool put(const void *s,uint64_t n) {
    if(output_failed)return false;
    output_failed=!user_log_write(&output,s,n);
    return !output_failed;
}
static inline bool text(const char *s) {
    return put(s,user_strlen(s));
}
static inline bool flush(void) {
    if(output_failed)return false;
    output_failed=!user_log_flush(&output);
    return !output_failed;
}
static inline bool number(uint64_t n) {
    char s[20];
    unsigned i=20;
    do {
        s[--i]='0'+n%10;
        n/=10;
    }
    while(n);
    return put(s+i,20-i);
}
static inline bool diagnostic_text(user_log *log,const char *s) {
    return user_log_write(log,s,user_strlen(s));
}
static inline int error(const char *name,const char *operand,int64_t code) {
    user_log log;
    log.used=0;
    log.diagnostic=true;
    char s[20];
    unsigned i=sizeof s;
    uint64_t magnitude=code<0?0-(uint64_t)code:(uint64_t)code;
    const char *reason = native_error_text(magnitude);
    do {
        s[--i]='0'+magnitude%10;
        magnitude/=10;
    } while(magnitude);
    (void)(diagnostic_text(&log,name)&&diagnostic_text(&log,": ")&&diagnostic_text(&log,operand)&&
        diagnostic_text(&log,": error ")&&(code>=0||diagnostic_text(&log,"-"))&&
        user_log_write(&log,s+i,sizeof s-i)&&diagnostic_text(&log,": ")&&
        diagnostic_text(&log,reason)&&diagnostic_text(&log,"\n")&&user_log_flush(&log));
    return 1;
}
static inline int usage(const char *s) {
    user_log log;
    log.used=0;
    log.diagnostic=true;
    (void)(diagnostic_text(&log,"usage: ")&&diagnostic_text(&log,s)&&diagnostic_text(&log,"\n")&&user_log_flush(&log));
    return 2;
}
static inline bool decimal(const char *s,uint64_t *out) {
    uint64_t n=0;
    if(!*s)return false;
    while(*s) {
        if(*s<'0'||*s>'9'||n>(UINT64_MAX-(*s-'0'))/10)return false;
        n=n*10+(*s++-'0');
    }
    *out=n;
    return true;
}
static inline int64_t open_counted_path(const char *s,uint64_t bytes,uint64_t flags,uint64_t rights) {
    gultall_fs_open_desc d= {
        48,1,flags,PTR(s),bytes,rights
    };
    return gultall_fs_open(PTR(&d));
}
static inline int64_t open_path(const char *s,uint64_t flags,uint64_t rights) {
    return open_counted_path(s,user_strlen(s),flags,rights);
}

/* Resolve and check the kind without acquiring directory metadata or enumeration. */
static inline int64_t probe_directory(const char *path) {
    int64_t handle = open_path(path, GULTALL_FS_DIRECTORY, 0);
    return handle < 0 ? handle : gultall_handle_close(handle);
}

/* A view of an operand. All-separator paths name the root and have no basename.
 * Callers using only the counted name must enforce requires_directory. */
typedef struct {
    const char *spelling;
    uint64_t bytes, end, basename;
    bool requires_directory;
} path_operand;

static inline path_operand parse_path_operand(const char *spelling) {
    uint64_t bytes = user_strlen(spelling), end = bytes;
    while (end && spelling[end - 1] == '/') --end;
    uint64_t basename = end;
    while (basename && spelling[basename - 1] != '/') --basename;
    return (path_operand){spelling, bytes, end, basename, end != bytes};
}
static inline int64_t path_call(unsigned call,const char *s,uint64_t flags) {
    gultall_fs_path_desc d= {
        40,1,flags,PTR(s),user_strlen(s)
    };
    if(call==28)return gultall_fs_mkdir(PTR(&d));
    if(call==34)return gultall_fs_remove(PTR(&d));
    return gultall_fs_chdir(PTR(&d));
}
static inline int64_t metadata(uint64_t h,gultall_fs_metadata *m) {
    gultall_fs_metadata_desc d= {
        40,1,0,h,PTR(m)
    };
    return gultall_fs_stat(PTR(&d));
}
static inline int64_t io(unsigned call,uint64_t h,void *buf,uint64_t n,uint64_t at) {
    gultall_fs_io_desc d= {
        56,1,0,h,PTR(buf),n,at
    };
    return call==29?gultall_fs_read(PTR(&d)):gultall_fs_write(PTR(&d));
}
static inline int64_t truncate_file(uint64_t h) {
    gultall_fs_truncate_desc d= {
        40,1,0,h,0
    };
    return gultall_fs_truncate(PTR(&d));
}
static inline int64_t quarantine_query_handle(uint64_t h) {
    gultall_fs_quarantine_desc d = {
        sizeof d, 1, GULTALL_QUARANTINE_HANDLE, GULTALL_QUARANTINE_QUERY, h, 0
    };
    return gultall_fs_quarantine(&d);
}
static inline int64_t quarantine_set_handle(uint64_t h) {
    gultall_fs_quarantine_desc d = {
        sizeof d, 1, GULTALL_QUARANTINE_HANDLE, GULTALL_QUARANTINE_SET, h, 0
    };
    return gultall_fs_quarantine(&d);
}
/* Open existing or create exclusively; retry a create race through ordinary open.
 * Neither opening nor obtaining metadata truncates a destination. */
static inline int64_t destination(const char *s) {
    int64_t h=open_path(s,0,26);
    if(h!=-2)return h;
    h=open_path(s,1,26);
    return h==-17?open_path(s,0,26):h;
}
/* Return zero with a NUL-terminated path, or a negative errno. The caller owns b. */
static inline int64_t cwd(user_buffer *b) {
    if(!user_grow(b,4096))return -12;
    for(;;) {
        gultall_fs_buffer_desc d= {
            40,1,0,PTR(b->data),b->capacity-1
        };
        int64_t n=gultall_fs_getcwd(PTR(&d));
        if(n==-34) {
            if(b->capacity>UINT64_MAX/2||!user_grow(b,b->capacity*2))return -12;
            continue;
        }
        if(n<0)return n;
        b->length=n;
        b->data[n]=0;
        return 0;
    }
}
/* All option-parsing commands accept --. A lone '-' remains an operand. */
static inline int operands(uint64_t argc,const char **argv) {
    #ifdef GULTALL_GENERATED_COMMAND
    (void)argc;(void)argv;return 1;
    #else
    uint64_t i=1;
    if(i<argc&&user_equal(argv[i],"--"))return 2;
    if(i<argc&&argv[i][0]=='-'&&argv[i][1])return -1;
    return 1;
    #endif
}
static inline bool regular(uint64_t h) {
    gultall_fs_metadata m;
    return metadata(h,&m)==0&&m.kind==1;
}
static inline int finish(int status) {
    return flush()?status:1;
}
#endif

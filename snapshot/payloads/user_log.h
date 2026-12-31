#ifndef GULTALL_USER_LOG_H
#define GULTALL_USER_LOG_H
#include "user_memory.h"
/* One continuation owns this writer. 256 is the native console transfer bound,
 * not a line/name limit. Short lines emit in one call; long lines stream chunks.
 * No heap allocation is needed, including while diagnosing allocation failure. */
typedef struct { unsigned char bytes[256]; uint64_t used; bool diagnostic; } user_log;
static inline bool user_log_flush(user_log *log) {
    uint64_t sent=0;
    while(sent<log->used) {
        int64_t n=log->diagnostic
            ?gultall_stderr_write(log->bytes+sent,log->used-sent)
            :gultall_console_write((uint64_t)(log->bytes+sent),log->used-sent);
        if(n<=0 || (uint64_t)n>log->used-sent)return false;
        sent+=(uint64_t)n;
    }
    log->used=0;return true;
}
static inline bool user_log_write(user_log *log,const void *bytes,uint64_t count) {
    const unsigned char *p=bytes;
    for(uint64_t i=0;i<count;i++) {
        log->bytes[log->used++]=p[i];
        if((p[i]=='\n' || log->used==sizeof log->bytes) && !user_log_flush(log))return false;
    }
    return true;
}
#endif

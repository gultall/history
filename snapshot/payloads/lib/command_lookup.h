/* Shared shell/man PATH candidate iteration. Name and PATH are borrowed until
 * exhaustion; path is owned by the caller. Empty components mean cwd; unset
 * PATH has no candidates. Returns 1 candidate, 0 end, -12 allocation failure. */
#ifndef GULTALL_COMMAND_LOOKUP_H
#define GULTALL_COMMAND_LOOKUP_H
#include "../user_memory.h"
typedef struct {const char *name,*search;uint64_t bytes,at;bool explicit_path,done;} command_lookup;
static inline command_lookup command_lookup_begin(const char *name,const char *path,uint64_t bytes,bool present) {
    command_lookup l={.name=name,.search=path,.bytes=bytes};
    for(const char *p=name;*p;p++)if(*p=='/')l.explicit_path=true;
    l.done=!l.explicit_path&&!present;return l;
}
static inline int command_lookup_next(command_lookup *l,user_buffer *path) {
    if(l->done)return 0;path->length=0;
    if(!l->explicit_path) {
        uint64_t end=l->at;while(end<l->bytes&&l->search[end]!=':')end++;
        if(end>l->at&&(!user_append(path,l->search+l->at,end-l->at)||!user_append(path,"/",1)))return -12;
        l->at=end;
    }
    if(!user_append(path,l->name,user_strlen(l->name))||!user_append(path,"",1))return -12;
    l->done=l->explicit_path||l->at==l->bytes;
    if(!l->done)l->at++;
    return 1;
}
#endif

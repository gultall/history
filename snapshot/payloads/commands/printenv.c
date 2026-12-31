#include "common.h"
#include "../lib/environment.h"
int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    int first=operands(s->argc,v);
    if(first<0)return usage("printenv [--] [NAME...]");
    // Validate all operands before output. Startup entries are already validated
    // and privately owned by this process; no mutable runtime copy is necessary.
    for(uint64_t i=first;i<s->argc;i++)if(!gultall_env_name((void*)v[i],user_strlen(v[i])))return usage("printenv [--] [NAME...]");
    const char *const *entries=gultall_environment_strings(s);
    uint64_t count=gultall_environment_count(s);
    if((uint64_t)first==s->argc) {
        for(uint64_t j=0;j<count;j++){text(entries[j]);text("\n");}
        return finish(0);
    }
    int status=0;
    for(uint64_t i=first;i<s->argc;i++) {
        bool found=false;uint64_t n=user_strlen(v[i]);
        for(uint64_t j=0;j<count;j++)if(gultall_env_matches((void*)entries[j],v[i],n)) {
            text(entries[j]+n+1);text("\n");found=true;break;
        }
        if(!found)status=1;
    }
    return finish(status);
}

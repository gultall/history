#include "shell.h"
int builtin_export(shell_state *s,const expanded_command *c) {
    int first=builtin_operands(c);
    if(first<0)return usage("export [--] [NAME[=value]...]");
    if((uint64_t)first==argument_count(c)) {
        const unsigned char *p=s->environment.storage.data;
        for(uint64_t i=0;i<s->environment.count;i++) {
            text((const char*)p);text("\n");p+=user_strlen((const char*)p)+1;
        }
        return finish(0);
    }
    for(uint64_t i=first;i<argument_count(c);i++) {
        const char *entry=argument(c,i);uint64_t n=0;
        while(entry[n]&&entry[n]!='=')n++;
        if(!gultall_env_name((const void*)entry,n))return usage("export [--] [NAME[=value]...]");
        int r;
        if(entry[n])r=shell_assign(s,entry,true);
        else {
            gultall_arg value={0};
            gultall_env_get(&s->variables,entry,n,&value);
            // Setting may invalidate a borrowed value: each runtime supports it,
            // and variables/environment are independently owned instances.
            r=gultall_env_set(&s->environment,entry,n,(void*)value.address,value.bytes)<0?1:0;
            if(!r)r=gultall_env_set(&s->variables,entry,n,(void*)value.address,value.bytes)<0?1:0;
        }
        if(r)return r==1?error("export","allocation",-12):r;
    }
    return 0;
}

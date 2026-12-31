#include "shell.h"
int builtin_unset(shell_state *s,const expanded_command *c) {
    int first=builtin_operands(c);
    if(first<0)return usage("unset [--] [NAME...]");
    for(uint64_t i=first;i<argument_count(c);i++) {
        const char *name=argument(c,i);uint64_t n=user_strlen(name);
        if(!gultall_env_name((void*)name,n))return usage("unset [--] [NAME...]");
        if(gultall_env_remove(&s->variables,name,n)<0||gultall_env_remove(&s->environment,name,n)<0)return error("unset","allocation",-12);
    }
    return 0;
}

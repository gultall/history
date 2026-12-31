#include "shell.h"
bool shell_scope_copy(shell_state *out,const shell_state *in) {
    *out=(shell_state){.status=in->status};
    if(!gultall_env_clone(&out->variables,&in->variables)&&!gultall_env_clone(&out->environment,&in->environment))return true;
    shell_scope_clear(out);return false;
}
void shell_scope_clear(shell_state *s) {
    gultall_env_clear(&s->variables);gultall_env_clear(&s->environment);
}
/* Called only on a private transaction/scope. Errors discard that scope, so
 * updating the all-values set and exported subset is atomic to the caller. */
int shell_assign(shell_state *s,const char *entry,bool exported) {
    uint64_t n=0;while(entry[n]&&entry[n]!='=')n++;
    if(!entry[n]||!gultall_env_name((const void*)entry,n))return 2;
    gultall_arg ignored;
    exported|=gultall_env_get(&s->environment,entry,n,&ignored)==1;
    if(gultall_env_set(&s->variables,entry,n,entry+n+1,user_strlen(entry+n+1))<0)return 1;
    if(exported&&gultall_env_set(&s->environment,entry,n,entry+n+1,user_strlen(entry+n+1))<0)return 1;
    return 0;
}

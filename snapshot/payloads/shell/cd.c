#include "shell.h"
int builtin_cd(shell_state *state,const expanded_command *c) {

    int i=builtin_operands(c);
    uint64_t n=argument_count(c);
    if(i<0||(uint64_t)i+1<n)return usage("cd [--] [directory]");
    gultall_arg home={0};
    bool has_home=gultall_env_get(&state->variables,"HOME",4,&home)==1;
    const char *path=(uint64_t)i==n?(has_home?(void*)home.address:"/"):argument(c,i);
    int64_t r=path_call(35,path,0);
    return r<0?error("cd",path,r):0;
}

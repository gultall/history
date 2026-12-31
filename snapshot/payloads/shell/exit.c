#include "shell.h"
int builtin_exit(shell_state *state,const expanded_command *c) {
    int i=builtin_operands(c);
    uint64_t n=argument_count(c),status=state->status;
    if(i<0||(uint64_t)i+1<n||((uint64_t)i<n&&(!decimal(argument(c,i),&status)||status>255)))return usage("exit [--] [0..255]");
    state->exiting=true;
    state->exit_status=status;
    return status;
}

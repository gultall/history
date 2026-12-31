#ifndef GULTALL_LINES_H
#define GULTALL_LINES_H
#include "common.h"
static inline bool line_options(uint64_t c,const char **v,uint64_t *first,uint64_t *n) {
    #ifdef GULTALL_GENERATED_COMMAND
    (void)c;(void)v;*first=1;
    return command_u64(command_get(&native_command_result,"lines")->value,n);
    #else
    uint64_t i=1;
    *n=10;
    if(i<c&&user_equal(v[i],"-n")) {
        if(++i>=c||!decimal(v[i++],n))return false;
    }
    if(i<c&&user_equal(v[i],"--"))i++;
    else if(i<c&&v[i][0]=='-'&&v[i][1])return false;
    *first=i;
    return true;
    #endif
}
#endif

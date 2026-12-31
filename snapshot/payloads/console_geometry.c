/* Focused C binding/raw-register geometry probe through the production syscall. */
#include "commands/common.h"
int payload_main(const gultall_startup *s __attribute__((unused))) {
    int64_t columns=gultall_console_control(1),rows=gultall_console_control(2);
    if(columns<=0||rows<=0||gultall_raw(44,1,UINT64_MAX,UINT64_MAX)!=columns||
       gultall_raw(44,2,UINT64_MAX,UINT64_MAX)!=rows||gultall_console_control(99)!=-95)return finish(1);
    text("GEOMETRY C columns=");number(columns);text(" rows=");number(rows);text(" PASS\n");return finish(0);
}

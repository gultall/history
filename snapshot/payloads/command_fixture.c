/* Qualification-only generated parser consumer. No private kernel hooks. */
#include "commands/common.h"
int payload_main(const gultall_startup *s) {
    text("COMMAND FIXTURE ");text(native_command_result.interface->id);text("\n");
    for(uint64_t i=0;i<native_command_result.interface->option_count;i++) {
        const command_option *o=&native_command_result.interface->options[i];
        const command_value *v=command_get(&native_command_result,o->id);
        text(o->id);text(" count=");number(v->count);text(" value=");text(v->value?v->value:"none");text("\n");
    }
    for(uint64_t i=1;i<s->argc;i++){text("operand=");text(((const char**)s->argv)[i]);text("\n");}
    return finish(0);
}

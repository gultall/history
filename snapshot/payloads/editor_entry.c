/* Dispatch the generated Editor desktop and preference command options. */
#include "lib/command.h"

const int command_failure_status = 1;
extern command_result native_command_result;
extern int editor_launch(const gultall_startup *);
extern int editor_tab_preference(const gultall_startup *, bool, uint64_t);

int payload_main(const gultall_startup *startup) {
    const command_value *set = command_get(&native_command_result, "set-tab-width");
    const command_value *inherit = command_get(&native_command_result, "inherit-tab-width");
    if ((set->count || inherit->count) && startup->argc != 1) return 2;
    uint64_t width = 0;
    if (set->count) {
        if (!command_u64(set->value, &width)) return 2;
        return editor_tab_preference(startup, false, width);
    }
    if (inherit->count) return editor_tab_preference(startup, true, 0);
    return editor_launch(startup);
}

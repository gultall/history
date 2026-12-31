/* Version-1 generated parser tables. Tables and argv are borrowed for the whole
 * parse/result lifetime. Result owns its buffers; clear it on every outcome.
 * Initialize results to {0}, clear before reuse. Tables must be validated and
 * generated for version 1 (at most 16 interface levels).
 * Instances are independent; callers synchronize access to a shared instance.
 * Return 0 success, 1 allocation failure, 2 invalid invocation. No side effects
 * occur before validation. Defaults never count as explicit occurrences. */
#ifndef GULTALL_COMMAND_H
#define GULTALL_COMMAND_H
#include "../user_memory.h"
typedef struct {const char *id,*metavar,*summary,*value;uint64_t min,max;bool numeric,unbounded;} command_argument;
typedef struct {const char *id,*short_name,*long_name,*summary,*metavar,*value;bool numeric,flag,repeatable;} command_option;
typedef struct {const char *option;const char *const *ids;uint64_t count;} command_constraint;
typedef struct command_interface {
    const char *id;unsigned mode;bool terminator,unknown_operand,clusters;
    const command_argument *arguments;uint64_t argument_count;
    const command_option *options;uint64_t option_count;
    const command_constraint *constraints;uint64_t constraint_count;
    const struct command_interface *const *children;uint64_t child_count;
} command_interface;
typedef struct {uint64_t count;const char *value;} command_value;
typedef struct {const command_interface *interface;user_buffer operands,values;} command_scope;
typedef struct {
    const command_interface *interface;
    user_buffer operands,values,ancestors;
    const char *error,*option,*related;
} command_result;
void command_clear(command_result *);
int command_parse(const command_interface *,uint64_t,const char *const *,command_result *);
/* Ancestors are owned command_scope entries in outermost-first order; their
 * options/operands remain available without inheriting into the child scope. */
const command_value *command_scope_get(const command_scope *,const char *);
const command_value *command_get(const command_result *,const char *);
bool command_u64(const char *,uint64_t *);
#endif

#ifndef GULTALL_SHELL_H
#define GULTALL_SHELL_H
#include "../commands/common.h"
#include "history.h"
#include "../lib/environment.h"
typedef struct {
    uint64_t begin,end;
}
source_span;
typedef enum {
    QUOTE_NONE,QUOTE_SINGLE,QUOTE_DOUBLE
}
quote_kind;
typedef enum {
    PART_LITERAL,PART_STATUS,PART_EMPTY,PART_PARAMETER
}
part_kind;
typedef struct {
    source_span span;
    part_kind kind;
    quote_kind quote;
    bool escaped;
    unsigned char byte;
    uint64_t name_at,name_bytes;
}
word_part;
typedef enum {
    TOKEN_WORD,TOKEN_OPERATOR
}
token_kind;
typedef struct {
    source_span span;
    token_kind kind;
    uint64_t first,count;
    bool assignment_value; // declaration operand: suppress field splitting
    uint64_t assignment_parts; // leading NAME= parts, zero for an ordinary word
}
shell_token;
typedef struct {
    user_buffer parts,tokens;
    const unsigned char *source; // borrowed complete line, through expansion
    uint64_t error_at;
    const char *error;
    bool exhausted;
}
lexed;
typedef struct {
    user_buffer words;
    const lexed *lex;
    source_span span;
}
simple_command;
typedef struct {
    user_buffer strings,arguments,assignments;
}
expanded_command;
typedef uint32_t shell_line_result;
enum { SHELL_LINE_DONE, SHELL_LINE_ISOLATED, SHELL_LINE_PRESERVE, SHELL_LINE_STOP };
typedef struct {
    gultall_environment environment,variables; // exported subset and all shell values
    shell_line_result line_result;
    unsigned status;
    bool exiting;
    unsigned exit_status;
    uint64_t power_endpoint;
}
shell_state;
bool shell_lex(const unsigned char *,uint64_t,lexed *);
bool shell_parse(const lexed *,simple_command *,uint64_t *);
bool shell_expand(const simple_command *,unsigned,const gultall_environment *,expanded_command *);
bool shell_scope_copy(shell_state *,const shell_state *);
void shell_scope_clear(shell_state *);
int shell_assign(shell_state *,const char *,bool);
int builtin_export(shell_state *,const expanded_command *);
int builtin_unset(shell_state *,const expanded_command *);
void shell_execute(shell_state *,const expanded_command *);
shell_line_result shell_line(const unsigned char *,uint64_t);
/* One interactive shell owns the configuration and prompt cell count.
 * Load before reading input and release on a normal return from the editor. */
void shell_prompt_start(const gultall_environment *environment);
void shell_prompt_end(void);
void shell_prompt(void);
void shell_redraw(uint64_t old_length,const unsigned char *,uint64_t length);
/* Paint an edit at the given byte boundary. The editor supplies ASCII cells
 * with cursor <= length. Return false if cursor presentation is unavailable. */
bool shell_edit_display(const unsigned char *line,uint64_t length,uint64_t cursor);
int shell_input(const gultall_startup *);
unsigned shell_status(void);
int builtin_cd(shell_state *,const expanded_command *);
int builtin_help(shell_state *,const expanded_command *);
int builtin_exit(shell_state *,const expanded_command *);
static inline uint64_t argument_count(const expanded_command *c) {
    return c->arguments.length/sizeof(gultall_arg);
}
static inline const char *argument(const expanded_command *c,uint64_t i) {
    return (void*)((gultall_arg*)c->arguments.data)[i].address;
}
static inline int builtin_operands(const expanded_command *c) {
    if(argument_count(c)>1&&user_equal(argument(c,1),"--"))return 2;
    if(argument_count(c)>1&&argument(c,1)[0]=='-'&&argument(c,1)[1])return -1;
    return 1;
}
#endif

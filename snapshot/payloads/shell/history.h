#ifndef GULTALL_SHELL_HISTORY_H
#define GULTALL_SHELL_HISTORY_H
#include "../user_memory.h"
/* One editor continuation owns packed immutable entries and a separate draft.
 * Offsets survive text-vector growth. No pointers into history escape a call. */
typedef struct { uint64_t offset,length; } history_entry;
typedef struct {
    user_buffer text,entries,draft;
    uint64_t position;
    bool browsing;
} shell_history;
void history_reset(shell_history *);
void history_free(shell_history *);
/* Nonblank submitted lines are stored verbatim, including unsuccessful commands.
 * Failure retains all old entries; execution need not fail just because storage
 * for history could not be funded. Line input must not alias owned history. */
bool history_record(shell_history *,const unsigned char *,uint64_t);
/* -1 allocation failure (line/navigation preserved), 0 boundary/no change,
 * 1 replacement. Up is older=true; Down at newest restores the pre-Up draft.
 * The input buffer must be exclusively owned, independent of history storage. */
int history_move(shell_history *,bool older,user_buffer *line);
#endif

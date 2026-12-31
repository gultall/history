#ifndef GULTALL_MANUAL_PAGER_H
#define GULTALL_MANUAL_PAGER_H
#include "manual_output.h"
#include "markdown.h"
/* Standard optional startup-v4 console input role is borrowed until manual_pager returns.
 * INFO does not consume input. Invalid/missing grants select plain output.
 * Requires columns > 0 and rows >= 2 from the validated terminal geometry.
 * Rendering is privately owned by caller, each encoded row resets its style.
 * With a resize layout, the pager may replace the rendering and row positions.
 * Pager funds row index, report and initial snapshot before controls; active
 * SYNC may fallibly grow inventory. All state is process-private, single caller.
 * No allocations in paint, cleanup or diagnostics. Caller closes startup handle.
 * Kernel lease checks enforce foreground isolation and revocation. */
bool manual_pager_input(const gultall_startup *,gultall_seat_info *);
typedef struct {
    const void *context;
    bool (*render)(const void *,uint64_t,user_buffer *,markdown_rows *);
    markdown_rows rows;
} manual_pager_layout;
manual_output_result manual_pager(user_buffer *,uint64_t,uint64_t,uint64_t,const gultall_seat_info *,const char *name,const char *hints,manual_pager_layout *);
#endif

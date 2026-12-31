#ifndef GULTALL_MANUAL_OUTPUT_H
#define GULTALL_MANUAL_OUTPUT_H
#include "../user_memory.h"
/* A completed private rendering is borrowed for this call. No allocation or
 * buffering. Dirty before first recovery byte, every dirty path cleans up.
 * Ordinary synchronous single-console foreground policy; no ownership grant.
 * Forced termination and concurrent writers remain outside this guarantee. */
typedef enum { MAN_UNCHANGED, MAN_RESTORED, MAN_RESTORE_FAILED } manual_restoration;
typedef struct { bool operation_ok; manual_restoration restoration; } manual_output_result;
manual_output_result manual_output(const user_buffer *,bool);
int manual_output_status(manual_output_result);
bool manual_direct(const char *);
bool manual_bytes(const unsigned char *,uint64_t);
/* Best-effort diagnostic on stderr, independent of presentation status. */
void manual_diagnostic(const char *);
#endif

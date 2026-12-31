#ifndef GULTALL_MANUAL_PLAIN_H
#define GULTALL_MANUAL_PLAIN_H
#include "manual.h"
#include "markdown.h"
/* Document must have passed manual_parse and manual_validate.
 * Prepare semantic output privately; no terminal/input operations. Rich output
 * uses the supplied cell width, plain wrapper uses 80 and preserves UTF-8.
 * Controls are escaped and tabs expand. Caller owns output; discard partial
 * output on failure and clear on all paths. Error message is static, NULL for
 * allocation/size failure; initialized on entry. */
bool manual_format(const manual_document *,uint64_t,const char *,bool,uint64_t,bool,user_buffer *,markdown_error *);
bool manual_format_rows(const manual_document *,uint64_t,const char *,bool,uint64_t,bool,user_buffer *,markdown_error *,markdown_rows *);
bool manual_plain(const manual_document *,uint64_t,const char *,bool,user_buffer *);
bool manual_safe_text(user_buffer *,const char *);
#endif

/* Untrusted owned JSON document. Input is decoded in place, nodes contain borrowed
 * pointers into it. Caller retains input until manual_clear. All allocations use
 * native fallible buffers; partial documents can always be cleared. */
#ifndef GULTALL_MANUAL_H
#define GULTALL_MANUAL_H
#include "command.h"
enum {M_OBJECT=1,M_ARRAY,M_STRING,M_NUMBER,M_BOOL,M_NULL};
typedef struct {char *key,*text;uint64_t number,first,next;unsigned type;} manual_node;
typedef struct {user_buffer nodes;unsigned char *at,*end;bool exhausted;const char *error;} manual_document;
bool manual_parse(manual_document *,unsigned char *,uint64_t);
bool manual_validate(manual_document *);
void manual_clear(manual_document *);
const manual_node *manual_at(const manual_document *,uint64_t);
uint64_t manual_field(const manual_document *,uint64_t,const char *);
uint64_t manual_count(const manual_document *,uint64_t);
bool manual_identity(const char *);
/* 0 is invalid/no match; validated documents have their root at node 1. */
uint64_t manual_select(const manual_document *,const char *,const char *);
#endif

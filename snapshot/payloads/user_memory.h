#ifndef GULTALL_USER_MEMORY_H
#define GULTALL_USER_MEMORY_H
#include "lib/gultall.h"
#include <stdbool.h>
typedef struct { unsigned char *data; uint64_t length, capacity; } user_buffer;
static inline void user_free(user_buffer *b) {
    if(b->data) gultall_release((uint64_t)b->data,b->capacity);
    *b=(user_buffer){0};
}
static inline bool user_grow(user_buffer *b,uint64_t bytes) {
    if(bytes<=b->capacity) return true;
    uint64_t n=b->capacity?b->capacity:4096;
    while(n<bytes) { if(n>UINT64_MAX/2) return false; n*=2; }
    int64_t address=gultall_allocate(0,n,3);
    if(address<0) return false;
    unsigned char *dst=(void*)(uint64_t)address;
    for(uint64_t i=0;i<b->length;i++) dst[i]=b->data[i];
    if(b->data && gultall_release((uint64_t)b->data,b->capacity)!=0) {
        gultall_release((uint64_t)dst,n); return false;
    }
    b->data=dst;b->capacity=n;return true;
}
static inline bool user_append(user_buffer *b,const void *src,uint64_t bytes) {
    if(bytes>UINT64_MAX-b->length || !user_grow(b,b->length+bytes)) return false;
    const unsigned char *p=src;
    for(uint64_t i=0;i<bytes;i++) b->data[b->length+i]=p[i];
    b->length+=bytes;return true;
}
static inline uint64_t user_strlen(const char *s) {uint64_t n=0;while(s[n])n++;return n;}
static inline bool user_equal(const char *a,const char *b) {
    while(*a && *a==*b){a++;b++;}return *a==*b;
}
#endif

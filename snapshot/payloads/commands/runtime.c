#include "common.h"
void *memcpy(void *d,const void *s,__SIZE_TYPE__ n) {
    unsigned char *a=d;
    const unsigned char *b=s;
    while(n--)*a++=*b++;
    return d;
}
void *memset(void *d,int v,__SIZE_TYPE__ n) {
    unsigned char *a=d;
    while(n--)*a++=(unsigned char)v;
    return d;
}

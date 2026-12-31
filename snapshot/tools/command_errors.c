/* Failure-path unit tests of real utility sources; these syscall stubs are never
 * linked into Gultall and do not serve as observable guest qualification. */
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "../payloads/commands/common.h"
static unsigned mode,writes,reads,closes,truncates;
int64_t gultall_test_raw(uint64_t n,uint64_t a,uint64_t b,uint64_t c){(void)b;(void)c;
    if(n==0)return (int64_t)b;
    if(n==52){assert(a==2);return (int64_t)c;}
    if(n==13){closes++;return 0;}
    if(n==27){const gultall_fs_open_desc *d=(void*)(uintptr_t)a;if(d->flags==2)return -20;return d->path_bytes==3?10:11;}
    if(n==31){const gultall_fs_metadata_desc *d=(void*)(uintptr_t)a;gultall_fs_metadata *m=(void*)(uintptr_t)d->output;*m=(gultall_fs_metadata){1,mode==3?1:d->handle,1,8};return 0;}
    if(n==33){truncates++;return mode==4?-12:0;}
    if(n==29){const gultall_fs_io_desc *d=(void*)(uintptr_t)a;reads++;if(mode==2)return -5;if(d->offset)return 0;memcpy((void*)(uintptr_t)d->buffer,"12345678",8);return 8;}
    if(n==30){writes++;return mode==1?3:-12;}
    assert(0);return -1;
}
extern int utility_main(const gultall_startup *);
int main(void){const char *argv[]={"utility","src","destination"};gultall_startup s={.argc=3,.argv=(uintptr_t)argv};
#ifdef TEST_COPY
    for(mode=0;mode<5;mode++){writes=reads=closes=truncates=0;assert(utility_main(&s)==1);assert(closes==2);if(mode==3)assert(truncates==0&&writes==0);if(mode==4)assert(writes==0);if(mode==1)assert(writes==1);}
#else
    for(mode=0;mode<2;mode++){writes=closes=truncates=0;assert(utility_main(&s)==1);assert(writes==1&&closes==1&&truncates==1&&reads==0);}
#endif
    puts("M13a utility incomplete-I/O/ENOMEM/cleanup unit paths PASS");
}

/* Actual cmp source against host-only syscall failures and partial reads.
 * Each invocation is a fresh utility process, just as separate guest commands. */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "../payloads/lib/gultall.h"
static unsigned mode,opens,closes,reads[2],allocations,live;
static unsigned char data[2][9000];
static uint64_t sizes[2],limit[2];
static char output[256];
static uint64_t output_size;
int64_t gultall_test_raw(uint64_t n,uint64_t a,uint64_t b,uint64_t c) {
    (void)c;
    if(n==3) {
        unsigned attempt=allocations++;
        if((mode==12&&attempt==0)||(mode==13&&attempt==1))return -12;
        void *p=malloc(b);assert(p);live++;return (int64_t)(uintptr_t)p;
    }
    if(n==4){assert(live);free((void*)(uintptr_t)a);live--;return 0;}
    if(n==52) {
        assert(a==2);
        a=b;
        b=c;
        n=0;
    }
    if(n==0) {
        if(mode==7||mode==15)return -5;
        if(mode==8||mode==16)return 0;
        assert(output_size+b<sizeof output);
        memcpy(output+output_size,(void*)a,b);output_size+=b;
        return b;
    }
    if(n==13){assert(a==1||a==2);closes++;return 0;}
    if(n==27){opens++;return mode==9&&opens==2?-2:(int64_t)opens;}
    if(n==29) {
        const gultall_fs_io_desc *d=(void*)a;
        assert(d->handle==1||d->handle==2);
        unsigned h=d->handle-1;reads[h]++;
        if(((mode==5&&h==0) || (mode==6&&h==1))&&d->offset>=3)return -5;
        if(d->offset>=sizes[h])return 0;
        uint64_t count=sizes[h]-d->offset;
        if(count>d->bytes)count=d->bytes;
        if(count>limit[h])count=limit[h];
        memcpy((void*)d->buffer,data[h]+d->offset,count);
        return count;
    }
    assert(0);return -1;
}
extern int utility_main(const gultall_startup *);
int main(int argc,char **argv) {
    assert(argc==2);mode=(unsigned)atoi(argv[1]);assert(mode<=16);
    sizes[0]=sizes[1]=9000;limit[0]=limit[1]=4096;
    for(unsigned i=0;i<9000;i++)data[0][i]=data[1][i]=(unsigned char)(i%251);
    int expected=0;
    if(mode==0)limit[0]=3;
    if(mode==1)limit[1]=7;
    if(mode==2){limit[0]=13;limit[1]=17;}
    if(mode==3){sizes[0]=8193;limit[0]=31;expected=1;}
    if(mode==4){sizes[1]=4097;limit[1]=29;expected=1;}
    if(mode==5||mode==6){limit[mode-5]=3;expected=2;}
    if(mode==7||mode==8){data[1][0]^=1;expected=2;}
    if(mode==9)expected=2;
    if(mode==10){data[1][4096]^=1;limit[0]=5;limit[1]=11;expected=1;}
    if(mode==11)sizes[0]=sizes[1]=0;
    if(mode>=12)expected=2;
    const char *args[]={"cmp",mode>=14?NULL:"left","right",NULL};
    const char *env[]={NULL};
    gultall_startup_environment s={
        .base={.size=sizeof s,.version=3,.argc=mode>=14?1:3,.argv=(uint64_t)args},
        .envp=(uint64_t)env,
    };
    int result=utility_main(&s.base);
    assert(result==expected);
    assert(closes==(mode>=12?0u:mode==9?1u:2u));
    assert(live==0);
    if(mode>=12)assert(opens==0);
    if(mode==12){assert(allocations==1);assert(strstr(output,"allocation failed"));}
    if(mode==13){assert(allocations==2);assert(strstr(output,"allocation failed"));}
    if(mode==14)assert(strstr(output,"usage: cmp"));
    if(mode==0||mode==1||mode==2)assert(!output_size);
    if(mode==3)assert(strstr(output,"EOF on left"));
    if(mode==4)assert(strstr(output,"EOF on right"));
    if(mode==5||mode==6)assert(strstr(output,"error -5"));
    if(mode==10)assert(strstr(output,"differ at byte 4097"));
    printf("cmp case=%u status=%d reads=%u/%u closes=%u PASS\n",mode,result,reads[0],reads[1],closes);
}

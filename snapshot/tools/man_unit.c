/* Host I/O adapter for the actual man command. Guest tests remain separate. */
#include <assert.h>
#include <stdbool.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#include "../payloads/lib/gultall.h"
static long live,handles,remaining=-1,reads=-1,output_after=-1;
static unsigned short_write;
#define INPUT_HANDLE 1000000
static const char *pager_keys;
static uint64_t input_at,input_phase,sequence,syncs;
static unsigned held_code;
static bool isolated;
static unsigned key_code(char c) {
    switch(c){case 'q':return 16;case ' ':return 57;case 'D':return 109;
    case 'U':return 104;case 'd':return 108;case 'u':return 103;default:return 30;}
}
static bool zero_output,writing;
static long writes,allocations,fail_at=-1,zero_at=-1;
int64_t gultall_test_raw(uint64_t call,uint64_t a,uint64_t b,uint64_t c) {
    (void)c;
    if(call==44){const char *v=getenv(a==1?"COLUMNS":"ROWS");return v?strtol(v,0,10):(a==1?80:25);}
    if(call==3){assert(!writing||getenv("ALLOW_ACTIVE_ALLOCATION"));allocations++;if(!remaining)return -12;if(remaining>0)remaining--;void *p=malloc(b);if(!p)return -12;live++;return (int64_t)(uintptr_t)p;}
    if(call==4){free((void*)(uintptr_t)a);live--;return 0;}
    if(call==52){assert(a==2);if(short_write&&c>short_write)c=short_write;return fwrite((void*)(uintptr_t)b,1,c,stderr);}
    if(call==0){writing=true;long index=writes++;if(b==12&&*(unsigned char*)a==24&&getenv("FAIL_CLEANUP"))return -5;if(index==fail_at)return -5;if(index==zero_at)return 0;if(zero_output)return 0;if(!output_after)return -5;if(output_after>0)output_after--;if(short_write&&b>short_write)b=short_write;return fwrite((void*)(uintptr_t)a,1,b,stdout);}
    if(call==45) {
        const gultall_console_desc *d=(const void*)(uintptr_t)a;
        assert(d->size==64 && d->version==1 && d->operation==30 && d->handle==INPUT_HANDLE &&
               !d->argument && !d->rights && !d->reserved[0] && !d->reserved[1]);
        assert(!isolated&&!writing);
        isolated=true;
        return 0;
    }
    if(call==37) {
        assert(a==INPUT_HANDLE&&pager_keys);
        if(b==0x200){gultall_seat_info *s=(void*)c;*s=(gultall_seat_info){64,1,1,40,64,1,0,2};return 0;}
        assert(b==0x201&&isolated);gultall_seat_state *s=(void*)c;
        unsigned count=writing&&getenv("GROW_SNAPSHOT")?64:1;
        if(!s->entry_capacity || s->entry_capacity<count){s->entry_count=count;return -34;}
        if(getenv("SYNC_ERROR")&&writing)return -19;
        gultall_seat_entry *e=(void*)s->entries;
        memset(e,0,count*sizeof *e);
        for(unsigned i=0;i<count;i++){e[i].source=i+1;e[i].flags=3;}
        if(getenv("HELD_Q")&&!syncs)e[0].keys[16/8]|=1u<<(16%8);
        if(writing&&getenv("FAIL_ACTIVE_ALLOCATION"))remaining=0;
        s->entry_count=count;s->stream_sequence=sequence;s->flags=2;s->aggregate_modifiers=0;
        syncs++;return 0;
    }
    if(call==27) {
        const gultall_fs_open_desc *d=(void*)(uintptr_t)a;
        const char *root=getenv("MAN_ROOT");size_t n=strlen(root)+1+d->path_bytes;
        char *path=malloc(n+1);assert(path);snprintf(path,n+1,"%s/%.*s",root,(int)d->path_bytes,(char*)(uintptr_t)d->path);
        int fd=open(path,O_RDONLY);free(path);if(fd<0)return -errno;handles++;return fd;
    }
    if(call==13){if(a==INPUT_HANDLE)return 0;assert(close(a)==0);handles--;return 0;}
    if(call==31) {
        const gultall_fs_metadata_desc *d=(void*)(uintptr_t)a;struct stat st;if(fstat(d->handle,&st))return -errno;
        *(gultall_fs_metadata*)(uintptr_t)d->output=(gultall_fs_metadata){1,st.st_ino,S_ISREG(st.st_mode)?1:2,st.st_size};return 0;
    }
    if(call==29) {
        const gultall_fs_io_desc *d=(void*)(uintptr_t)a;
        if(d->handle==INPUT_HANDLE) {
            assert(pager_keys&&d->bytes==40&&!d->offset);
            if(!input_phase) {
                char ch=pager_keys[input_at];
                if(!ch)return -19;
                if(ch=='!'){input_at++;return -75;}
                if(ch=='E'){input_at++;return -5;}
                if(ch=='A'){input_at++;const char *budget=getenv("ACTIVE_FAIL_AFTER");remaining=budget?strtol(budget,0,10):0;return -75;}
                held_code=key_code(ch);sequence++;
            }
            gultall_input_event e={sequence,1,sequence,1,held_code,input_phase<2?1:0,0,0};
            if(input_phase%2){e.type=0;e.code=0;e.value=0;}
            *(gultall_input_event*)d->buffer=e;
            input_phase++;
            if(input_phase==2)sequence++;
            if(input_phase==4){input_phase=0;input_at++;}
            return 40;
        }
        if(!reads)return -5;if(reads>0)reads--;
        uint64_t n=d->bytes;if(n>17)n=17;
        ssize_t got=pread(d->handle,(void*)(uintptr_t)d->buffer,n,d->offset);return got<0?-errno:got;
    }
    assert(!"unexpected syscall (man must never spawn or read input)");return -1;
}
extern int payload_main(const gultall_startup *);
int main(int argc,char **argv) {
    const char *f=getenv("FAIL_AFTER");if(f)remaining=strtol(f,0,10);
    f=getenv("READ_FAIL_AFTER");if(f)reads=strtol(f,0,10);
    f=getenv("OUTPUT_FAIL_AFTER");if(f)output_after=strtol(f,0,10);
    f=getenv("OUTPUT_FAIL_AT");if(f)fail_at=strtol(f,0,10);
    f=getenv("ZERO_AT");if(f)zero_at=strtol(f,0,10);
    zero_output=getenv("ZERO_OUTPUT")!=0;
    f=getenv("SHORT_WRITE");if(f)short_write=strtoul(f,0,10);
    pager_keys=getenv("PAGER_KEYS");
    const char *path=getenv("MAN_PATH");char *entry=0;const char *env[2]={0};uint64_t count=0;
    if(path){entry=malloc(strlen(path)+6);assert(entry);sprintf(entry,"PATH=%s",path);env[count++]=entry;}
    gultall_startup_console s={.base={.base={.size=96,.version=4,.argc=argc,.argv=(uint64_t)argv},.environment_count=count,.envp=(uint64_t)env},.console_input=pager_keys?INPUT_HANDLE:0};
    int result=payload_main(&s.base.base);assert(live==0&&handles==0);free(entry);
    fprintf(stderr,"status=%d\n",result);if(getenv("TRACE_ALLOCATIONS"))fprintf(stderr,"allocations=%ld\n",allocations);return 0;
}

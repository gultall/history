/* Execute the production consumer through mocked syscall boundaries. These
 * combined-failure tests complement real-driver QEMU qualification. */
#include <assert.h>
#include <stdbool.h>
#include <stdlib.h>
void *memcpy(void *, const void *, size_t);
void *memset(void *, int, size_t);
char *strstr(const char *, const char *);
#include "../payloads/lib/gultall.h"
static struct { int64_t result; gultall_input_event event; } records[40000];
static size_t count, cursor, output_length, live, syncs, growths;
static uint64_t sequence;
static unsigned char held[96];
static char output[32768];
static bool failed;
static int64_t out(uint64_t p,uint64_t n) {
    assert(n<=sizeof output-1-output_length);
    memcpy(output+output_length,(void*)p,n); output_length+=n;
    output[output_length]=0; return (int64_t)n;
}
static int64_t allocate(uint64_t b,uint64_t n,uint64_t p) {
    (void)b; (void)p;
    if(n==8192) { growths++; if(!failed) { failed=true; return -12; } }
    void *a=calloc(1,n); assert(a); live++; return (int64_t)(uintptr_t)a;
}
static int64_t release(uint64_t p,uint64_t n) { (void)n; assert(live); live--; free((void*)p); return 0; }
static int64_t close_handle(uint64_t h) { (void)h; return 0; }
static int64_t open_file(uint64_t p) { return ((gultall_fs_open_desc*)p)->flags?1:2; }
static int64_t enumerate(uint64_t p) {
    gultall_fs_enumerate_desc *d=(void*)p;
    if(d->cookie) return 0;
    memcpy((void*)d->buffer,"keyboard0",9);
    *(gultall_fs_entry*)d->result=(gultall_fs_entry){1,3,9,1}; return 1;
}
static int64_t fake_info(uint64_t h,gultall_input_info *p) {
    (void)h; *p=(gultall_input_info){64,1,1,40,64,96,3,0}; return 0;
}
static int64_t fake_caps(uint64_t h,gultall_input_caps *p) {
    (void)h; p->source=1; p->types=3; p->flags=2;
    p->keys[28/8]|=1u<<(28%8); p->keys[30/8]|=1u<<(30%8); return 0;
}
static int64_t sync_input(uint64_t h,gultall_input_state *p) {
    (void)h; memset(p,0,sizeof *p); p->size=144; p->version=1;
    p->source=1; p->flags=2;
    if(syncs++) {
        /* Snapshot includes Shift and lock keys held across loss. The new
         * sequence skips an Enter that was lost; that cannot end discard. */
        p->sequence=20000;
        for(unsigned i=0;i<96;i++) p->keys[i]=held[i];
    }
    return 0;
}
static int64_t read_file(uint64_t p) {
    assert(cursor<count);
    if(records[cursor].result==40)
        *(gultall_input_event*)((gultall_fs_io_desc*)p)->buffer=records[cursor].event;
    return records[cursor++].result;
}
#define gultall_console_write out
#define gultall_allocate allocate
#define gultall_release release
#define gultall_handle_close close_handle
#define gultall_fs_open open_file
#define gultall_fs_enumerate enumerate
#define gultall_input_get_info fake_info
#define gultall_input_get_caps fake_caps
#define gultall_input_sync sync_input
#define gultall_fs_read read_file
#include "../payloads/keyboard_line.c"
static keyboard_keys physical;
static void record(gultall_input_event e) {
    assert(count<sizeof records/sizeof *records);
    records[count].result=40; records[count++].event=e;
}
static void key(unsigned code,int value) {
    keyboard_key(&physical,code,value);
    unsigned mods=key_held(&physical,42)?1:0;
    ++sequence;
    record((gultall_input_event){sequence,1,sequence,1,code,value,0,mods});
    record((gultall_input_event){sequence,1,sequence,0,0,0,0,mods});
}
static void tap(unsigned code) { key(code,1); key(code,0); }
static void scenario(bool malformed) {
    count=cursor=output_length=live=syncs=growths=sequence=0;
    failed=false; physical=(keyboard_keys){0}; memset(output,0,sizeof output);
    for(unsigned i=0;i<4097;i++) tap(30);
    if(malformed) {
        /* A wrong-source complete report takes the same recovery path. */
        ++sequence;
        record((gultall_input_event){sequence,99,sequence,0,0,0,0,0});
    } else records[count++].result=-75;
    sequence=20000;
    physical=(keyboard_keys){0};
    for(unsigned i=0;i<3;i++) {
        unsigned code=(unsigned[]){42,58,69}[i];
        physical.held[code/8]|=1u<<(code%8);
    }
    memcpy(held,physical.held,sizeof held);
    /* A second loss while discarding must preserve the obligation too. */
    records[count++].result=-75;
    tap(48); /* Shift makes B, still suppressed. */
    key(42,0); key(58,0); key(69,0);
    tap(58); tap(69); /* Caps/Num tracked even during discard. */
    tap(48); tap(28); /* Observed Enter finally clears discard. */
    tap(30); tap(71); tap(28); /* Lock history => A7. */
    tap(58); /* Caps off; retry growth with retained backing. */
    for(unsigned i=0;i<4100;i++) tap(30);
    tap(28); records[count++].result=-19;
    const char *argv[]={"keyboard","1",0};
    gultall_startup_grant grant={99,8,25};
    const uint64_t envp[] = {0};
    gultall_startup_environment s={{80,3,0,2,(uint64_t)argv,1,(uint64_t)&grant,0},0,(uint64_t)envp};
    payload_main(&s.base);
    assert(cursor==count && live==0 && syncs==3 && growths==2);
    assert(strstr(output,"line allocation failed; discarding through Enter\n"));
    assert(strstr(output,"resynchronized observed state; Caps Lock and Num Lock reset off\n"));
    assert(!strstr(output,"\nB\n") && !strstr(output,"\nb\n"));
    char *reset=strstr(output,"resynchronized observed state; Caps Lock and Num Lock reset off\n");
    assert(reset);
    char *last=strstr(reset+1,"resynchronized observed state; Caps Lock and Num Lock reset off\n");
    assert(last);
    char *line=strstr(output,"\nA7\n"); assert(line);
    /* Nothing from the failed line may appear between reset and the next line. */
    assert(last+sizeof("resynchronized observed state; Caps Lock and Num Lock reset off")-1==line);
    line+=4;
    for(unsigned i=0;i<4100;i++) assert(line[i]=='a');
    assert(line[4100]=='\n');
}
int main(void) { scenario(false); scenario(true); return 0; }

/* Exercise the production shell Enter/report boundary around a child wait. */
#include <assert.h>
#include <stdlib.h>
#include <string.h>
#define GULTALL_SYSCALL_TEST
#include "../payloads/shell/shell.h"
static unsigned prompts,lines,syncs,read_at;
static long live;
static bool failed_sync,retain_input,input_lost;
void shell_prompt(void){prompts++;}
void shell_redraw(uint64_t n,const unsigned char *s,uint64_t m){(void)n;(void)s;(void)m;assert(0);}
bool shell_edit_display(const unsigned char *s,uint64_t n,uint64_t cursor){(void)s;(void)n;(void)cursor;assert(0);return false;}
unsigned shell_status(void){return 0;}
shell_line_result shell_line(const unsigned char *s,uint64_t n) {
    if(lines && retain_input && !input_lost)assert(n==2&&s[0]=='a'&&s[1]=='y');
    else assert(n==1&&s[0]==(lines?'y':'x'));
    if(++lines!=1)return SHELL_LINE_DONE;
    return retain_input?SHELL_LINE_PRESERVE:SHELL_LINE_ISOLATED;
}
#define SEAT_CONSUMER
#define SHELL_CONSUMER
#define number keyboard_number
#include "../payloads/keyboard_line.c"
#include "../payloads/shell/history.c"
int64_t gultall_test_raw(uint64_t call,uint64_t a,uint64_t b,uint64_t c) {
    if(call==0)return b;
    if(call==3){void *p=malloc(b);assert(p);live++;return (int64_t)p;}
    if(call==4){free((void*)a);live--;return 0;}
    if(call==13||call==41)return 0;
    if(call==37) {
        if(b==0x103)return 1;
        if(b==0x200){*(gultall_seat_info*)c=(gultall_seat_info){64,1,1,40,64,1,0,2};return 0;}
        assert(b==0x201);gultall_seat_state *s=(void*)c;
        assert(s->version==2);
        if(!s->entry_capacity){s->entry_count=1;return -34;}
        if(syncs&&failed_sync)return -12;
        gultall_seat_entry *e=(void*)s->entries;
        *e=(gultall_seat_entry){.source=1,.flags=3};
        s->entry_count=1;s->stream_sequence=syncs?(retain_input&&!input_lost?2:100):0;s->flags=2;
        s->reserved=syncs&&input_lost?7:0;
        syncs++;return 0;
    }
    if(call==29) {
        // x, then Enter+a in one report. Child return establishes sequence 100;
        // the old suffix and SYN must not run or overwrite that new boundary.
        static const gultall_input_event events[]={
            {1,1,1,1,45,1,0,0},{1,1,1,0,0,0,0,0},
            {2,1,2,1,28,1,0,0},{2,1,2,1,30,1,0,0},{2,1,2,0,0,0,0,0},
            {3,1,101,1,21,1,0,0},{3,1,101,0,0,0,0,0},
            {4,1,102,1,28,1,0,0},{4,1,102,0,0,0,0,0}
        };
        if(read_at==sizeof events/sizeof *events)return -19;
        gultall_fs_io_desc *d=(void*)a;
        gultall_input_event event=events[read_at++];
        if(retain_input && !input_lost && event.sequence>=101) {
            event.sequence-=98;
            // Submit the second line via Keypad Enter while the original
            // Enter is still held in this fixture.
            if(event.sequence==4 && event.code==28)event.code=96;
        }
        *(gultall_input_event*)d->buffer=event;return 40;
    }
    assert(0);return -1;
}
int main(void) {
    uint64_t argv[]={0};
    gultall_startup_console startup={.base={.base={96,4,0,0,(uint64_t)argv,0,0,0},.envp=(uint64_t)argv},.console_output=1,.console_input=1};
    shell_input(&startup.base.base);
    assert(lines==2&&prompts==3&&syncs==2&&!live);
    prompts=lines=syncs=read_at=0;failed_sync=true;
    shell_input(&startup.base.base);
    assert(lines==1&&prompts==1&&syncs==1&&!live);
    prompts=lines=syncs=read_at=0;failed_sync=false;retain_input=true;
    shell_input(&startup.base.base);
    assert(lines==2&&prompts==3&&syncs==2&&!live);
    prompts=lines=syncs=read_at=0;input_lost=true;
    shell_input(&startup.base.base);
    assert(lines==2&&prompts==3&&syncs==2&&!live);
    return 0;
}

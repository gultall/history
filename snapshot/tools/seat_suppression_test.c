/* Actual shared consumer: held keys cannot act across a fresh routing boundary,
 * while physical modifiers and independent keyboards retain their meanings. */
#include <assert.h>
#include <stdlib.h>
#include <string.h>
#define GULTALL_SYSCALL_TEST
#define SHELL_CONSUMER
#include "../payloads/seat_keyboard.h"
static long live;
int64_t gultall_test_raw(uint64_t call,uint64_t a,uint64_t b,uint64_t c) {
    if(call==3){void *p=malloc(b);assert(p);live++;return (int64_t)p;}
    if(call==4){free((void*)a);live--;return 0;}
    assert(call==37&&b==0x201);gultall_seat_state *s=(void*)c;
    if(s->entry_capacity<2){s->entry_count=2;return -34;}
    gultall_seat_entry *e=(void*)s->entries;memset(e,0,2*sizeof(*e));
    e[0].source=1;e[1].source=2;e[0].flags=e[1].flags=3;
    for(unsigned i=0;i<4;i++){unsigned code=(unsigned[]){30,42,58,103}[i];e[0].keys[code/8]|=1u<<(code%8);}
    s->entry_count=2;s->stream_sequence=0;s->aggregate_modifiers=1;s->flags=2;return 0;
}
static uint64_t sequence,time;
static keyboard_keys locks;
static unsigned key(uint64_t source,unsigned code,int value,unsigned modifiers){
    gultall_input_event events[]={{time+1,source,sequence+1,1,code,value,0,modifiers},{time+1,source,sequence+1,0,0,0,0,modifiers}};
    assert(valid_report(events,2,&locks,sequence,time));
    unsigned action=seat_key(&locks,&events[0]);sequence++;time++;return action;
}
int main(void){
    assert(seat_synchronize(1,&locks,&sequence,&time)==0);
    assert(key(1,30,2,1)==0); // boundary-held printable repeat
    assert(key(2,30,1,1)=='A'); // independent keyboard, physical Shift retained
    assert(key(1,103,2,1)==0); // boundary-held history navigation
    assert(key(1,103,0,1)==0&&key(1,103,1,1)==KEYBOARD_UP);
    assert(key(1,42,0,0)==0);
    assert(key(1,30,0,0)==0&&key(1,30,1,0)=='a');
    assert(key(1,58,2,0)==0&&!locks.caps);
    assert(key(1,58,0,0)==0&&key(1,58,1,0)==0&&locks.caps);
    user_free(&inventory);user_free(&suppressed);assert(!live);return 0;
}

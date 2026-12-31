/* Actual userspace history, allocator and buffers; only syscalls are host stubs. */
#include <assert.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#include "../payloads/shell/history.h"
#define SHELL_CONSUMER
#include "../payloads/keyboard_layout.h"
static long remaining=-1,live;
int64_t gultall_test_raw(uint64_t n,uint64_t a,uint64_t b,uint64_t c) {
    (void)c;
    if(n==3) {
        if(!remaining)return -12;
        if(remaining>0)remaining--;
        void *p=malloc(b);assert(p);live++;return (intptr_t)p;
    }
    if(n==4){free((void*)(uintptr_t)a);live--;return 0;}
    assert(0);return -1;
}
static void equals(const user_buffer *b,const char *s) {
    assert(b->length==strlen(s));assert(!memcmp(b->data,s,b->length));
}
static void set_line(user_buffer *line,const char *s) {
    line->length=0;assert(user_append(line,s,strlen(s)));
}
static void record(shell_history *h,const char *s) {assert(history_record(h,(void*)s,strlen(s)));}
int main(void) {
    keyboard_keys keys={0};
    assert(keyboard_key(&keys,103,1)==KEYBOARD_UP);
    assert(keyboard_key(&keys,103,1)==0);
    assert(keyboard_key(&keys,103,2)==KEYBOARD_UP);
    assert(keyboard_key(&keys,103,0)==0);
    assert(keyboard_key(&keys,103,2)==0);
    assert(keyboard_key(&keys,108,1)==KEYBOARD_DOWN);
    assert(keyboard_key(&keys,1,1)==KEYBOARD_ESCAPE);
    keyboard_key(&keys,29,1);keyboard_key(&keys,108,0);
    assert(keyboard_key(&keys,108,1)==0);

    shell_history h={0};user_buffer line={0};
    set_line(&line,"draft");
    assert(history_move(&h,true,&line)==0);equals(&line,"draft");
    assert(history_move(&h,false,&line)==0);
    record(&h," \t ");assert(!h.entries.length);
    record(&h,"echo first");record(&h,"echo second");
    assert(history_move(&h,true,&line)==1);equals(&line,"echo second");
    assert(history_move(&h,true,&line)==1);equals(&line,"echo first");
    assert(history_move(&h,true,&line)==0);equals(&line,"echo first");
    set_line(&line,"edited recall");
    assert(history_move(&h,false,&line)==1);equals(&line,"echo second");
    assert(history_move(&h,false,&line)==1);equals(&line,"draft");
    assert(history_move(&h,false,&line)==0);
    assert(history_move(&h,true,&line)==1);equals(&line,"echo second");
    history_reset(&h);set_line(&line,""); // Escape's editor/navigation transaction
    assert(history_move(&h,false,&line)==0);equals(&line,"");
    assert(history_move(&h,true,&line)==1);equals(&line,"echo second");
    assert(history_move(&h,true,&line)==1);equals(&line,"echo first");
    record(&h,"echo first"); // Executed recalls become ordinary newest entries.
    assert(history_move(&h,true,&line)==1);equals(&line,"echo first");
    history_free(&h);user_free(&line);assert(!live);

    // Entries/text grow beyond their initial pages with no population ceiling.
    for(unsigned i=0;i<700;i++)record(&h,"echo packed command");
    assert(h.entries.length/sizeof(history_entry)==700);
    for(unsigned i=0;i<700;i++)assert(history_move(&h,true,&line)==1);
    assert(history_move(&h,true,&line)==0);
    for(unsigned i=0;i<700;i++)assert(history_move(&h,false,&line)==1);
    assert(!line.length);
    history_free(&h);user_free(&line);assert(!live);

    for(long failure=0;failure<3;failure++) {
        remaining=failure;bool ok=history_record(&h,(void*)"first",5);remaining=-1;
        assert(h.entries.length/sizeof(history_entry)==(ok?1:0));
        history_free(&h);assert(!live);
    }
    // Every fallible record/recall stage, including preserving an 8 KiB draft.
    static unsigned char long_line[9000];memset(long_line,'x',sizeof long_line);
    for(long failure=0;failure<3;failure++) {
        remaining=-1;record(&h,"old");
        remaining=failure;
        bool ok=history_record(&h,long_line,sizeof long_line);
        remaining=-1;
        assert(h.entries.length/sizeof(history_entry)==(ok?2:1));
        assert(history_move(&h,true,&line)==1);
        if(ok)assert(line.length==sizeof long_line);else equals(&line,"old");
        history_free(&h);user_free(&line);assert(!live);
    }
    for(long failure=0;failure<2;failure++) {
        remaining=-1;record(&h,"tiny");assert(user_append(&line,long_line,sizeof long_line));
        remaining=failure;int moved=history_move(&h,true,&line);remaining=-1;
        if(moved<0){assert(!h.browsing);assert(line.length==sizeof long_line);}
        else {equals(&line,"tiny");assert(history_move(&h,false,&line)==1);assert(line.length==sizeof long_line);}
        history_free(&h);user_free(&line);assert(!live);
    }
    remaining=-1;assert(history_record(&h,long_line,sizeof long_line));set_line(&line,"draft");
    remaining=1;assert(history_move(&h,true,&line)==-1);remaining=-1;
    equals(&line,"draft");assert(!h.browsing); // replacement growth fails after draft funding
    assert(history_move(&h,true,&line)==1);assert(line.length==sizeof long_line);
    history_free(&h);user_free(&line);assert(!live);
    assert(history_record(&h,long_line,sizeof long_line));record(&h,"short");set_line(&line,"draft");
    assert(history_move(&h,true,&line)==1);equals(&line,"short");
    uint64_t old_position=h.position;
    remaining=0;assert(history_move(&h,true,&line)==-1);remaining=-1;
    equals(&line,"short");assert(h.browsing && h.position==old_position);
    assert(history_move(&h,true,&line)==1);assert(line.length==sizeof long_line);
    assert(history_move(&h,false,&line)==1);equals(&line,"short");
    assert(history_move(&h,false,&line)==1);equals(&line,"draft");
    history_free(&h);user_free(&line);assert(!live);
    puts("M13a history navigation/drafts/packing/allocation rollback PASS");
}

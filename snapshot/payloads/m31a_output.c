/* Qualification-only ordinary console child. The shell must recover style
 * and parser state after both its ordinary exit and its user fault. */
#include "commands/common.h"

int payload_main(const gultall_startup *startup) {
    uint64_t input=gultall_console_input(startup);
    if(!input)return 1;
    if(startup->argc!=2)return 2;
    const char *const *args=(const void*)startup->argv;
    if(user_equal(args[1],"isolate-idle")) {
        gultall_seat_entry entry;
        gultall_seat_state snapshot={80,1,PTR(&entry),1,0,0,0,0,0,0};
        if(gultall_console_isolate_input(input)!=0 || gultall_seat_sync(input,&snapshot)!=0 ||
           !text("i") || !flush())return 1;
        gultall_wait_result result={0};
        gultall_wait_desc wait={64,1,1,0,0,gultall_monotonic_time()+500000000,PTR(&result),0};
        return gultall_process_wait(PTR(&wait))!=-110;
    }
    if(user_equal(args[1],"read-one")) {
        gultall_seat_entry entry;
        gultall_seat_state snapshot={80,1,PTR(&entry),1,0,0,0,0,0,0};
        if(gultall_seat_sync(input,&snapshot)!=0 || (entry.keys[30/8]&(1u<<(30%8))))return 1;
        gultall_input_event event;
        gultall_fs_io_desc read={56,1,0,input,PTR(&event),sizeof event,0};
        if(gultall_fs_read(PTR(&read))!=sizeof event || event.code!=30 || event.value!=1)return 1;
        if(gultall_fs_read(PTR(&read))!=sizeof event || event.type || event.code)return 1;
        return 0;
    }
    if(user_equal(args[1],"sync-after-loss")) {
        gultall_seat_entry entry;
        gultall_seat_state snapshot={80,1,PTR(&entry),1,0,0,0,0,0,0};
        uint64_t loss=0;
        return gultall_seat_sync_with_loss(input,&snapshot,&loss)!=0 || !loss;
    }
    if(user_equal(args[1],"writer"))return !text("w") || !flush();
    if(user_equal(args[1],"cancel-writer")) {
        int64_t written=gultall_console_write(PTR("w"),1);
        if(written!=-13 && written!=-125)return 1;
        // A denied write alone would let the child exit before host close can
        // terminate it. Stay live to test the session's separate ownership.
        gultall_wait_result result={0};
        gultall_wait_desc wait={64,1,1,0,0,gultall_monotonic_time()+60000000000,PTR(&result),0};
        return gultall_process_wait(PTR(&wait))!=-110;
    }
    if(user_equal(args[1],"two words")) {
        text("two words\n");
        return flush()?23:1;
    }
    bool fault=user_equal(args[1],"fault");
    if(!fault && !user_equal(args[1],"normal"))return 2;
    text("\x1b[31m\x1b[?25ltype now\n");
    if(!flush())return 1;
    gultall_wait_result result={0};
    gultall_wait_desc wait={64,1,1,0,0,gultall_monotonic_time()+1500000000,PTR(&result),0};
    if(gultall_process_wait(PTR(&wait))!=-110)return 1;
    if(!text("unfinished\x1b[") || !flush())return 1;
    if(fault)__asm__ volatile("ud2");
    return 0;
}

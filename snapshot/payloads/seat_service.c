/* Actual init respawn probe: persistent ramfs epoch, real seat input and SYNC. */
#include "user_memory.h"
#define PTR(p) ((uint64_t)(p))
void *memcpy(void*d,const void*s,__SIZE_TYPE__ n){unsigned char*a=d;const unsigned char*b=s;while(n--)*a++=*b++;return d;}
void *memset(void*d,int v,__SIZE_TYPE__ n){unsigned char*a=d;while(n--)*a++=v;return d;}
static void check(bool v){if(!v){const char msg[]="M12D service FAIL\n";gultall_console_write(PTR(msg),sizeof msg-1);gultall_exit_status(1);}}
#define SAY(s) check(gultall_console_write(PTR(s),sizeof(s)-1)==sizeof(s)-1)
static int64_t read_one(uint64_t h,gultall_input_event *e){gultall_fs_io_desc d={56,1,0,h,PTR(e),40,0};return gultall_fs_read(PTR(&d));}
int payload_main(const gultall_startup *startup){
    check(gultall_startup_valid(startup) && startup->grant_count==2);
    // The explicit diagnostic domain appends a rights-free manager after
    // the configured seat subscription. Console output is bound separately.
    const gultall_startup_grant *grants=(const void*)startup->grants;
    check(grants[0].handle && grants[0].type==GULTALL_SEAT_SUBSCRIPTION &&
          grants[0].rights==GULTALL_SEAT_CONSUME);
    check(grants[1].handle && grants[1].type==GULTALL_INPUT_MANAGER && grants[1].rights==0);
    uint64_t h=grants[0].handle;
    gultall_input_event e;check(read_one(h,&e)==-75); // Init must leave each new queue unsynchronized.
    user_buffer inventory={0};gultall_seat_state s={.size=80,.version=1};
    for(;;){s.entries=PTR(inventory.data);s.entry_capacity=inventory.capacity/128;int64_t r=gultall_seat_sync(h,&s);if(r==-11)continue;if(r==-34){check(s.entry_count<=UINT64_MAX/128 && user_grow(&inventory,s.entry_count*128));continue;}check(r==0);break;}
    gultall_fs_open_desc open={48,1,1,PTR("/seat-epoch"),11,3};int64_t file=gultall_fs_open(PTR(&open));if(file==-17){open.flags=0;file=gultall_fs_open(PTR(&open));}check(file>0);
    uint64_t epoch=0;gultall_fs_io_desc io={56,1,0,file,PTR(&epoch),8,0};int64_t n=gultall_fs_read(PTR(&io));check(n==0 || n==8);epoch++;check(gultall_fs_write(PTR(&io))==8);gultall_handle_close(file);
    if(epoch==1){SAY("M12D respawn first synchronized\n");check(read_one(h,&e)==40 && e.type==1 && e.code==42 && e.value==1);SAY("M12D respawn first partial report left unread\n");user_free(&inventory);return 0;}
    check(epoch==2 && s.aggregate_modifiers==1);SAY("M12D respawn replacement synchronized held Shift\n");
    check(read_one(h,&e)==40 && e.type==1 && e.code==42 && e.value==0);check(read_one(h,&e)==40 && !e.type);
    SAY("M12D respawn fresh subscription PASS\n");user_free(&inventory);
    for(;;){gultall_wait_result result={0};gultall_wait_desc wait={64,1,1,0,0,gultall_monotonic_time()+1000000000,PTR(&result),0};check(gultall_process_wait(PTR(&wait))==-110);}
}

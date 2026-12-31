#include "support.h"

#define check(condition) do { if (!(condition)) { hook(0x1ff, __LINE__); __builtin_trap(); } } while (0)

THREAD_ENTRY(unlinker) {
    int64_t result=gultall_object_unlink(argument);
    check(result==0 || result==-2);
    return result==0 ? 1 : 2;
}
static uint64_t endpoint(uint64_t slots, uint64_t maximum) {
    gultall_endpoint_desc d={40,1,0,slots,maximum};
    int64_t h=gultall_endpoint_create((uint64_t)&d); check(h>0); return h;
}
static void records(void) {
    uint64_t h=endpoint(2,8), v=19;
    gultall_message_desc d={48,1,0,h,(uint64_t)&v,8};
    check(gultall_message_send((uint64_t)&d)==8);
    v=31; check(gultall_message_send((uint64_t)&d)==8);
    check(gultall_message_send((uint64_t)&d)==-11);
    d.buffer=0; check(gultall_message_receive((uint64_t)&d)==-14);
    d.buffer=(uint64_t)&v;
    check(gultall_message_receive((uint64_t)&d)==8 && v==19);
    check(gultall_message_receive((uint64_t)&d)==8 && v==31);
    d.bytes=9; d.buffer=0; check(gultall_message_send((uint64_t)&d)==-90);
    d.bytes=7; check(gultall_message_receive((uint64_t)&d)==-90);
    d.bytes=0; check(gultall_message_send((uint64_t)&d)==0);
    d.bytes=8; d.buffer=(uint64_t)&v;
    check(gultall_endpoint_shutdown(h)==0);
    check(gultall_message_send((uint64_t)&d)==-32);
    check(gultall_message_receive((uint64_t)&d)==0);
    check(gultall_message_receive((uint64_t)&d)==-32);
    check(gultall_endpoint_shutdown(h)==0);
    check(gultall_handle_close(h)==0); check(gultall_endpoint_shutdown(h)==-9);
}
int payload_main(const gultall_startup *startup) {
    gultall_endpoint_desc d={40,1,0,1,8};
    check(gultall_endpoint_create(0)==-14);
    d.slots=0; check(gultall_endpoint_create((uint64_t)&d)==-22);
    d.slots=1; d.flags=UINT64_C(1)<<63;
    check(gultall_endpoint_create((uint64_t)&d)==-95);
    d.flags=GULTALL_ENDPOINT_SENSITIVE;
    int64_t sensitive=gultall_endpoint_create((uint64_t)&d);
    check(sensitive>0 && gultall_handle_close(sensitive)==0);
    d.flags=0; d.maximum=UINT64_MAX; check(gultall_endpoint_create((uint64_t)&d)==-22);
    d.maximum=8; d.version=2; check(gultall_endpoint_create((uint64_t)&d)==-22);
    records();
    check(gultall_object_unlink(0)==-9);
    uint64_t h=endpoint(1,8), dir=gultall_grant(startup,startup->grant_count-1);
    check(gultall_object_unlink(h)==-22);
    gultall_publish_desc p={64,1,0,dir,(uint64_t)"name",4,h,3};
    int64_t binding=gultall_object_publish((uint64_t)&p); check(binding>0);
    check(gultall_object_publish((uint64_t)&p)==-17);
    check(gultall_endpoint_shutdown(binding)==-13);
    p.name=(uint64_t)"alias"; p.name_bytes=5;
    int64_t alias_binding=gultall_object_publish((uint64_t)&p); check(alias_binding>0);
    p.name=(uint64_t)"name"; p.name_bytes=4;
    p.name=(uint64_t)"../x"; check(gultall_object_publish((uint64_t)&p)==-22);
    p.name=(uint64_t)".."; p.name_bytes=2; check(gultall_object_publish((uint64_t)&p)==-22);
    p.name=(uint64_t)"name"; p.name_bytes=4;
    gultall_open_desc o={64,1,0,dir,(uint64_t)"name",4,4,4};
    check(gultall_object_open((uint64_t)&o)==-13);
    o.flags=4; check(gultall_object_open((uint64_t)&o)==-95); o.flags=0;
    o.rights=0; int64_t observe=gultall_object_open((uint64_t)&o); check(observe>0);
    check(gultall_endpoint_shutdown(observe)==-13); check(gultall_handle_close(observe)==0);
    o.type=3; check(gultall_object_open((uint64_t)&o)==-9); o.type=4;
    o.rights=1; int64_t send=gultall_object_open((uint64_t)&o); check(send>0);
    o.rights=2; int64_t receive=gultall_object_open((uint64_t)&o); check(receive>0);
    check(gultall_handle_close(h)==0);
    int64_t alias=gultall_object_open((uint64_t)&o); check(alias>0);
    check(gultall_handle_close(alias)==0);
    check(gultall_endpoint_shutdown(send)==-13);
    gultall_message_desc m={48,1,0,(uint64_t)send,(uint64_t)&h,8};
    check(gultall_message_send((uint64_t)&m)==8);
    check(gultall_handle_close(receive)==0); /* true last receive close */
    check(gultall_object_open((uint64_t)&o)==-32);
    check(gultall_message_send((uint64_t)&m)==-32);
    check(gultall_object_unlink(send)==-13);
    uint64_t first=spawn(unlinker_entry,binding), second=spawn(unlinker_entry,binding);
    uint64_t one=gultall_thread_join(first), two=gultall_thread_join(second);
    check(one+two==3); /* exactly one detached the publication */
    check(gultall_handle_close(first)==0); check(gultall_handle_close(second)==0);
    check(gultall_object_unlink(binding)==-2);
    check(gultall_object_open((uint64_t)&o)==-2);
    o.name=(uint64_t)"alias"; o.name_bytes=5; o.rights=1;
    int64_t alias_open=gultall_object_open((uint64_t)&o); check(alias_open>0);
    check(gultall_handle_close(alias_open)==0);
    check(gultall_object_unlink(alias_binding)==0); check(gultall_handle_close(alias_binding)==0);
    o.name=(uint64_t)"name"; o.name_bytes=4;
    /* Restart uses a fresh endpoint; old numeric handles remain bound to the
       terminal old endpoint, even after the same name is republished. */
    uint64_t fresh=endpoint(1,8); p.object=fresh;
    int64_t replacement=gultall_object_publish((uint64_t)&p); check(replacement>0);
    m.endpoint=send; check(gultall_message_send((uint64_t)&m)==-32);
    o.rights=1; int64_t new_send=gultall_object_open((uint64_t)&o); check(new_send>0);
    m.endpoint=new_send; check(gultall_message_send((uint64_t)&m)==8);
    m.endpoint=fresh; check(gultall_message_receive((uint64_t)&m)==8);
    check(gultall_handle_close(new_send)==0); check(gultall_handle_close(fresh)==0);
    check(gultall_object_unlink(binding)==-2); /* cannot remove replacement */
    check(gultall_handle_close(binding)==0);
    check(gultall_object_unlink(replacement)==0);
    check(gultall_handle_close(replacement)==0);
    check(gultall_handle_close(send)==0);
    /* ENDPOINT_LOCAL_RECEIVE: publishing SEND works, publishing RECEIVE
       returns EACCES even with directory PUBLISH, and leaves the name absent. */
    gultall_endpoint_ex_desc local_desc={48,1,GULTALL_ENDPOINT_LOCAL_RECEIVE,1,8,0};
    int64_t local_rx=gultall_endpoint_create_ex((uint64_t)&local_desc); check(local_rx>0);
    gultall_publish_desc lp={64,1,0,dir,(uint64_t)"local-send",10,(uint64_t)local_rx,1};
    int64_t local_send_binding=gultall_object_publish((uint64_t)&lp); check(local_send_binding>0);
    gultall_open_desc lo={64,1,0,dir,(uint64_t)"local-send",10,4,1};
    int64_t local_send_open=gultall_object_open((uint64_t)&lo); check(local_send_open>0);
    check(gultall_handle_close(local_send_open)==0);
    check(gultall_object_unlink(local_send_binding)==0);
    check(gultall_handle_close(local_send_binding)==0);
    lp.name=(uint64_t)"local-rx"; lp.name_bytes=8; lp.rights=2;
    check(gultall_object_publish((uint64_t)&lp)==-13);
    lp.rights=3;
    check(gultall_object_publish((uint64_t)&lp)==-13);
    lo.name=(uint64_t)"local-rx"; lo.name_bytes=8; lo.rights=0;
    check(gultall_object_open((uint64_t)&lo)==-2);
    check(gultall_handle_close(local_rx)==0);
    /* Preserve a reduced publication beyond this publisher's handle and process. */
    o.name=(uint64_t)"copy"; o.rights=1;
    int64_t inherited=gultall_object_open((uint64_t)&o); check(inherited>0);
    p.name=(uint64_t)"left"; p.object=inherited; p.rights=1;
    int64_t persistent=gultall_object_publish((uint64_t)&p); check(persistent>0);
    check(gultall_handle_close(persistent)==0); /* closing is not unlink */
    check(gultall_handle_close(inherited)==0);
    hook(0x140,0);
    gultall_exit();

    return 0;
}

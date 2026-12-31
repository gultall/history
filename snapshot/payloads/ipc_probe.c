#include "support.h"
int payload_main(const gultall_startup *startup) {
    uint64_t mode = gultall_argument(startup) & 255;
    if (mode==14) {
        uint64_t foreign=gultall_argument(startup) >> 8, value=1;
        gultall_message_desc d={48,1,0,foreign,(uint64_t)&value,8};
        check(gultall_endpoint_shutdown(foreign)==-9);
        check(gultall_message_send((uint64_t)&d)==-9);
    }
    if (mode != 8) {
    gultall_publish_desc denied={64,1,0,gultall_grant(startup,startup->grant_count-1),(uint64_t)"bad",3,0,1};
    check(gultall_object_publish((uint64_t)&denied)==-13);
    gultall_open_desc denied_open={64,1,GULTALL_OPEN_UNLINK,gultall_grant(startup,startup->grant_count-1),(uint64_t)"copy",4,4,0};
    check(gultall_object_open((uint64_t)&denied_open)==-13);
    }
    gultall_open_desc o = {64,1,1,gultall_grant(startup,startup->grant_count-1),(uint64_t)"copy",4,4,7};
    if (mode==10 || mode==11 || mode==12) o.rights=2;
    if (mode==14) o.rights=1;
    if (mode == 8) o.flags |= GULTALL_OPEN_UNLINK;
    if (mode == 4 || mode == 5) { o.name = (uint64_t)"gone"; }
    int64_t h = gultall_object_open((uint64_t)&o);
    if (mode == 5) { check(h == -125); hook(0x140,0); gultall_exit(); }
    if (mode == 7) { check(h == -32); hook(0x140,0); gultall_exit(); }
    check(h > 0);
    check(gultall_object_unlink(h)==(mode==8 ? -2 : -13));
    hook(0x141,h);
    int64_t b = gultall_allocate(0,8192,3); check(b > 0);
    for (uint64_t i=0;i<8192;i+=8) WORD(b+i)=i;
    gultall_message_desc d={48,1,0,h,(uint64_t)b,8192};
    if (mode==14) {
        hook(0x145,0); /* receiver retirement is observed before returning */
        check(gultall_message_send((uint64_t)&d)==-32);
        gultall_endpoint_desc create={40,1,0,1,8};
        int64_t other=gultall_endpoint_create((uint64_t)&create); check(other>0);
        uint64_t value=73;
        gultall_message_desc m={48,1,0,other,(uint64_t)&value,8};
        check(gultall_message_send((uint64_t)&m)==8);
        value=0;
        check(gultall_message_receive((uint64_t)&m)==8 && value==73);
        check(gultall_handle_close(other)==0);
        hook(0x140,0); gultall_exit();
    }
    if (mode==10) { hook(0x143,0); hook(0x142,0); gultall_exit(); }
    if (mode==11 || mode==12) {
        if (gultall_argument(startup) & 256) {
            uint64_t handle = 0;
            gultall_message_result result = {0};
            gultall_receive_ex_desc attached = {72,1,0,h,(uint64_t)b,8192,(uint64_t)&handle,1,(uint64_t)&result};
            check(gultall_message_receive_ex((uint64_t)&attached)==8);
            check(result.bytes==8 && result.handles==1);
            check(gultall_handle_close(handle)==0);
        } else check(gultall_message_receive((uint64_t)&d)==8);
        check(WORD(b)==mode-10);
        hook(0x140,0); gultall_exit();
    }
    if (mode==9) {
        int64_t missing=gultall_allocate_demand(0,8192,3); check(missing>0);
        BYTE(missing)=0; /* only first page populated */
        uint64_t bad=(uint64_t)missing+4096-47;
        uint64_t good=(uint64_t)b+4096-47;
        for (uint64_t i=0;i<48;i++) BYTE(good+i)=((unsigned char *)&d)[i];
        for (uint64_t i=0;i<47;i++) BYTE(bad+i)=((unsigned char *)&d)[i];
        hook(0x143,0); /* driver exhausts real frames after all preparation */
        hook(0x144,0);
        check(gultall_message_receive(bad)==-14);
        hook(0x144,0);
        check(gultall_message_receive(good)==32);
        hook(0x144,0);
        hook(0x140,0); gultall_exit();
    }
    if (mode==2) check(gultall_message_send((uint64_t)&d)==8192);
    else check(gultall_message_receive((uint64_t)&d)>=0);
    if (mode == 6 || mode == 8) { hook(0x140,0); gultall_exit(); }
    hook(0x142,0); /* cancellation tests must never reach this continuation */
    gultall_exit();

    return 0;
}

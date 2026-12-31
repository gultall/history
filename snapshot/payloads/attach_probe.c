#include "support.h"
int payload_main(const gultall_startup *startup) {
    uint64_t mode = gultall_argument(startup);
    if (mode == 5) {
        gultall_endpoint_ex_desc ep = {48,1,0,1,8,1};
        hook(0x147,4);
        for (unsigned i=0;i<64;++i) {
            int64_t queue = gultall_endpoint_create_ex((uint64_t)&ep); check(queue > 0);
            check(gultall_handle_close(queue) == 0);
        }
        hook(0x147,5);
        int64_t queue = gultall_endpoint_create_ex((uint64_t)&ep); check(queue > 0);
        int64_t target = gultall_endpoint_create_ex((uint64_t)&ep); check(target > 0);
        uint64_t send_only = 0;
        gultall_message_result result = {0};
        gultall_receive_ex_desc recv = {
            72, 1, GULTALL_RECEIVE_NONBLOCK, queue, 0, 0,
            (uint64_t)&send_only, 1, (uint64_t)&result
        };
        check(gultall_message_receive_ex((uint64_t)&recv) == -11);
        gultall_authenticated_message_result authenticated = {0};
        recv.flags |= GULTALL_RECEIVE_INCLUDE_SENDER;
        recv.result = (uint64_t)&authenticated;
        check(gultall_message_receive_ex((uint64_t)&recv) == -13);
        recv.flags = GULTALL_RECEIVE_NONBLOCK;
        recv.result = (uint64_t)&result;
        gultall_attachment grant = {target,1};
        gultall_send_ex_desc send = {64,1,0,queue,0,0,(uint64_t)&grant,1};
        check(gultall_message_send_ex((uint64_t)&send) == 0);
        check(gultall_message_receive_ex((uint64_t)&recv) == 0);
        check(result.bytes == 0 && result.handles == 1);
        grant.rights = 2;
        check(gultall_message_send_ex((uint64_t)&send) == 0);
        check(gultall_handle_close(target) == 0);
        // The queued grant is now the target's only RECEIVE authority. Destroying
        // its carrier must release that grant before the close syscall returns.
        check(gultall_handle_close(queue) == 0);
        send.endpoint = send_only; send.count = 0;
        check(gultall_message_send_ex((uint64_t)&send) == -32);
        check(gultall_handle_close(send_only) == 0);
        hook(0x147,5);
        hook(0x147,1); gultall_exit();
    }
    if (mode == 3) {
        gultall_endpoint_ex_desc ep = {48,1,0,1,8,0};
        int64_t reply = gultall_endpoint_create_ex((uint64_t)&ep); check(reply > 0);
        uint64_t mutex = new_mutex();
        gultall_semaphore_desc sem_desc = {40,1,0,1,1};
        int64_t sem = gultall_semaphore_create((uint64_t)&sem_desc); check(sem > 0);
        gultall_attachment grants[] = {{reply,7},{mutex,6},{sem,2}};
        uint64_t value = 42;
        gultall_send_ex_desc d = {64,1,0,gultall_grant(startup,startup->grant_count-1),(uint64_t)&value,8,(uint64_t)grants,3};
        check(gultall_message_send_ex((uint64_t)&d) == 8);
        // source-close race tests may already have closed reply.
        int64_t closed = gultall_handle_close(reply); check(closed == 0 || closed == -9);
        check(gultall_handle_close(mutex) == 0); check(gultall_handle_close(sem) == 0);
        hook(0x147,1); gultall_exit();
    }
    if (mode == 4) {
        uint64_t value = 1;
        gultall_attachment grant = {gultall_grant(startup,0),0};
        gultall_send_ex_desc d = {64,1,0,gultall_grant(startup,startup->grant_count-1),(uint64_t)&value,8,(uint64_t)&grant,1};
        int64_t result = gultall_message_send_ex((uint64_t)&d);
        check(result == 8 || result == -40);
        hook(0x147,result == 8 ? 2 : 3); gultall_exit();
    }
    hook(0x147,0);
    uint64_t value = 0, handles[3] = {0};
    gultall_message_result result = {0};
    gultall_receive_ex_desc d = {72,1,0,gultall_grant(startup,startup->grant_count-1),(uint64_t)&value,8,(uint64_t)handles,3,(uint64_t)&result};
    int64_t received = gultall_message_receive_ex((uint64_t)&d);
    if (mode == 1) { check(received == -12); hook(0x147,1); gultall_exit(); }
    check(received == 8 && result.bytes == 8 && result.handles == 3);
    for (unsigned i=0;i<3;++i) check(gultall_handle_close(handles[i]) == (mode == 2 ? -9 : 0));
    hook(0x147,1); gultall_exit();

    return 0;
}

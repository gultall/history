#include "support.h"
int payload_main(const gultall_startup *s) {
    uint64_t mode = gultall_argument(s);
    uint64_t type = (mode & 1) ? GULTALL_SEMAPHORE : GULTALL_MUTEX;
    uint64_t h;
    if (mode == 12) { hook(0x146,4); gultall_exit(); }
    if (mode == 10 || mode == 11) {
        gultall_semaphore_desc sd = {40,1,0,1,1};
        h = mode == 10 ? new_mutex() : gultall_semaphore_create((uint64_t)&sd);
        gultall_publish_desc d = {64,1,0,gultall_grant(s,s->grant_count-1),(uint64_t)"sync",4,h,6};
        check(gultall_object_publish((uint64_t)&d) > 0);
        hook(0x146,1); // publisher remains alive until a peer owns it
        hook(0x146,2);
        gultall_exit();
    }
    gultall_open_desc d = {64,1,0,gultall_grant(s,s->grant_count-1),(uint64_t)"sync",4,type,6};
    int64_t opened = gultall_object_open((uint64_t)&d); check(opened > 0); h = opened;
    hook(0x146,1);
    if (mode == 8) {
        check(gultall_mutex_lock(h) == -130);
    } else if (mode == 4) { // independently opened terminally abandoned mutex
        check(gultall_mutex_lock(h) == -130);
        check(gultall_mutex_try_lock(h) == -130);
    } else {
        check((type == GULTALL_MUTEX ? gultall_mutex_lock(h) : gultall_semaphore_acquire(h)) == 0);
        if (mode == 6) check(gultall_handle_close(h) == 0);
        hook(0x146,2);
        if (mode == 2 || mode == 6 || mode == 3) gultall_exit();
        check((type == GULTALL_MUTEX ? gultall_mutex_unlock(h) : gultall_semaphore_release(h)) == 0);
    }
    hook(0x146,3);
    gultall_exit();

    return 0;
}

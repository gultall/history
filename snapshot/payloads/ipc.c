#define PAYLOAD_NORMAL
#include "support.h"
#include "user_memory.h"
static void ipc_check(int ok, unsigned line) {
    if (ok) return;
    char message[] = "\nIPC check failed at line 000\n";
    message[26] = '0' + line / 100;
    message[27] = '0' + (line / 10) % 10;
    message[28] = '0' + line % 10;
    gultall_console_write((uint64_t)message, sizeof(message)-1);
    gultall_exit_status(1);
}
#define check(c) ipc_check((c), __LINE__)
#define REPORT(s) gultall_console_write((uint64_t)(s), sizeof(s)-1)
#ifdef COORDINATOR
static uint64_t make(void) {
    gultall_endpoint_ex_desc d = {48,1,0,2,8,3};
    int64_t h = gultall_endpoint_create_ex((uint64_t)&d); check(h > 0); return h;
}
static uint64_t publish(uint64_t dir, const char *name, uint64_t h, uint64_t rights) {
    gultall_publish_desc d = {64,1,0,dir,(uint64_t)name,4,h,rights};
    int64_t binding = gultall_object_publish((uint64_t)&d); check(binding > 0); return binding;
}
#endif
#ifdef WORKER
static uint64_t open_object(uint64_t dir, const char *name, uint64_t type, uint64_t rights) {
    gultall_open_desc d = {64,1,1,dir,(uint64_t)name,4,type,rights};
    int64_t h = gultall_object_open((uint64_t)&d); check(h > 0); return h;
}
#endif
static void send_word(uint64_t h, uint64_t value) {
    gultall_message_desc d = {48,1,0,h,(uint64_t)&value,8};
    check(gultall_message_send((uint64_t)&d) == 8);
}
static uint64_t receive_word(uint64_t h) {
    uint64_t value = 0;
    gultall_message_desc d = {48,1,0,h,(uint64_t)&value,8};
    check(gultall_message_receive((uint64_t)&d) == 8); return value;
}
int payload_main(const gultall_startup *startup) {
    check(gultall_expect_grants(startup,2,5,
#ifdef COORDINATOR
3
#else
1
#endif
));
    const char **argv=(void*)startup->argv;
#ifdef COORDINATOR
    check(startup->argc==1);
#else
    check(startup->argc==3 && user_equal(argv[1],"--worker") &&
          (user_equal(argv[2],"1") || user_equal(argv[2],"2")));
#endif
    (void)argv;
    uint64_t dir = gultall_grant(startup,startup->grant_count-1);
#ifdef COORDINATOR
    uint64_t work = make(), reply = make(), ack = make(), service = make();
    uint64_t mutex = new_mutex();
    gultall_semaphore_desc sd = {40,1,0,1,1};
    int64_t sem = gultall_semaphore_create((uint64_t)&sd); check(sem > 0);
    check(gultall_semaphore_release(sem) == -75);
    uint64_t bindings[] = {publish(dir,"work",work,2), publish(dir,"back",reply,1),
        publish(dir,"acks",ack,2), publish(dir,"lock",mutex,6), publish(dir,"gate",sem,6), publish(dir,"caps",service,2)};
    uint64_t sum = 0;
    for (uint64_t job = 1; job <= 100; job += 2) {
        send_word(work,job); send_word(work,job+1);
        uint64_t seen = 0;
        for (unsigned i=0;i<2;++i) {
            uint64_t id = receive_word(reply);
            check(id == job || id == job+1);
            uint64_t bit = 1ULL << (id-job); check(!(seen & bit)); seen |= bit;
            send_word(ack,id);
            uint64_t result = receive_word(reply); check(result == id * id); sum += result;
        }
        check(seen == 3);
    }
    check(sum == 338350);
    for (unsigned i=0;i<2;++i) {
        send_word(work,0); check(receive_word(reply) == 0);
        uint64_t private_reply = make(), delegated_mutex = new_mutex();
        gultall_semaphore_desc grant_desc = {40,1,0,1,1};
        int64_t delegated_sem = gultall_semaphore_create((uint64_t)&grant_desc); check(delegated_sem > 0);
        check(gultall_mutex_lock(delegated_mutex) == 0);
        gultall_attachment grants[] = {{private_reply,1},{delegated_mutex,6},{delegated_sem,2}};
        uint64_t request = 123;
        gultall_send_ex_desc request_desc = {64,1,0,service,(uint64_t)&request,8,(uint64_t)grants,3};
        check(gultall_message_send_ex((uint64_t)&request_desc) == 8);
        check(receive_word(private_reply) == 1);
        check(gultall_mutex_unlock(delegated_mutex) == 0);
        check(gultall_handle_close(delegated_mutex) == 0);
        check(receive_word(private_reply) == 2);
        check(gultall_semaphore_release(delegated_sem) == 0);
        check(gultall_handle_close(delegated_sem) == 0);
        check(receive_word(private_reply) == 3);
        check(gultall_handle_close(private_reply) == 0);
    }
    REPORT("\nATTACH: private reply and shared mutex/semaphore delegation PASS\n");
    for (unsigned i=0;i<6;++i) {
        check(gultall_object_unlink(bindings[i]) == 0);
        check(gultall_handle_close(bindings[i]) == 0);
    }
    REPORT("\nIPC: independent processes verified 100 jobs; sum=338350 PASS\n");
    REPORT("\nSHARED_SYNC: named mutex/semaphore transactions=100 sum=338350 PASS\n");
#else
    uint64_t work = open_object(dir,"work",GULTALL_ENDPOINT,2);
    uint64_t service = open_object(dir,"caps",GULTALL_ENDPOINT,2);
    uint64_t reply = open_object(dir,"back",GULTALL_ENDPOINT,1);
    uint64_t ack = open_object(dir,"acks",GULTALL_ENDPOINT,2);
    uint64_t mutex = open_object(dir,"lock",GULTALL_MUTEX,6);
    uint64_t sem = open_object(dir,"gate",GULTALL_SEMAPHORE,6);
    for (;;) {
        uint64_t job = receive_word(work);
        if (!job) { send_word(reply,0); break; }
        // Acquire the transaction mutex before service admission. Waiting for
        // the permit holds the mutex while the preceding worker returns its
        // permit, exercising peer release without shared userspace memory.
        check(gultall_mutex_lock(mutex) == 0);
        check(gultall_semaphore_acquire(sem) == 0);
        send_word(reply,job); check(receive_word(ack) == job);
        send_word(reply,job * job);
        check(gultall_mutex_unlock(mutex) == 0);
        check(gultall_semaphore_release(sem) == 0);
    }
    uint64_t request = 0, grants[3] = {0};
    gultall_message_result result = {0};
    gultall_receive_ex_desc request_desc = {72,1,0,service,(uint64_t)&request,8,(uint64_t)grants,3,(uint64_t)&result};
    check(gultall_message_receive_ex((uint64_t)&request_desc) == 8);
    check(request == 123 && result.bytes == 8 && result.handles == 3);
    gultall_message_desc denied = {48,1,0,grants[0],(uint64_t)&request,8};
    check(gultall_message_receive((uint64_t)&denied) == -13);
    check(gultall_object_unlink(grants[0]) == -22);
    check(gultall_mutex_try_lock(grants[1]) == -16);
    send_word(grants[0],1);
    check(gultall_mutex_lock(grants[1]) == 0);
    check(gultall_mutex_unlock(grants[1]) == 0);
    check(gultall_semaphore_release(grants[2]) == -13);
    check(gultall_semaphore_acquire(grants[2]) == 0);
    send_word(grants[0],2);
    check(gultall_semaphore_acquire(grants[2]) == 0);
    send_word(grants[0],3);
    for (unsigned i=0;i<3;++i) check(gultall_handle_close(grants[i]) == 0);
#endif
    return 0;
}

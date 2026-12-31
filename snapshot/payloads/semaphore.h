#ifndef PAYLOAD_SEMAPHORE_H
#define PAYLOAD_SEMAPHORE_H
#include "support.h"
static uint64_t new_semaphore(uint64_t initial, uint64_t maximum) {
    gultall_semaphore_desc d = {40, 1, 0, initial, maximum};
    int64_t h = gultall_semaphore_create((uint64_t)&d);
    check(h > 0);
    return h;
}
/* One producer and one consumer, four reusable slots. Each semaphore transfer
 * publishes the slot contents before the peer reads or overwrites that slot. */
THREAD_ENTRY(semaphore_producer) {
    (void)argument;
    for (uint64_t i = 1; i <= 1000; ++i) {
        check(gultall_semaphore_acquire(WORD(0x600040)) == 0);
        WORD(0x600080 + ((i-1) % 4)*8) = i;
        check(gultall_semaphore_release(WORD(0x600048)) == 0);
    }
    return 1000;
}
THREAD_ENTRY(semaphore_consumer) {
    (void)argument;
    uint64_t sum = 0;
    for (uint64_t i = 1; i <= 1000; ++i) {
        check(gultall_semaphore_acquire(WORD(0x600048)) == 0);
        uint64_t value = WORD(0x600080 + ((i-1) % 4)*8);
        check(value == i);
        sum += value;
        check(gultall_semaphore_release(WORD(0x600040)) == 0);
        if (i == 500) {
            static const char message[] = "\nSEMAPHORE: consumed=500 sequence verified\n";
            gultall_console_write((uint64_t)message, sizeof(message)-1);
        }
    }
    check(sum == 500500);
    return sum;
}
static void semaphore_demo(void) {
    WORD(0x600040) = new_semaphore(4, 4);
    WORD(0x600048) = new_semaphore(0, 4);
    uint64_t consumer = spawn(semaphore_consumer_entry, 0);
    uint64_t producer = spawn(semaphore_producer_entry, 0);
    check(gultall_thread_join(producer) == 1000);
    check(gultall_thread_join(consumer) == 500500);
    check(gultall_handle_close(producer) == 0);
    check(gultall_handle_close(consumer) == 0);
    check(gultall_handle_close(WORD(0x600040)) == 0);
    check(gultall_handle_close(WORD(0x600048)) == 0);
    static const char message[] = "\nSEMAPHORE: produced=1000 consumed=1000 sum=500500 PASS\n";
    gultall_console_write((uint64_t)message, sizeof(message)-1);
}
#endif

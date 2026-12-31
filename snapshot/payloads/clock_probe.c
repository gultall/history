/* Optional native M14 diagnostic. Syscall 40 samples the shared clock from an
 * ordinary migratable process; a finite empty wait exercises idle/deadlines. */
#include "commands/common.h"
int payload_main(const gultall_startup *s) {
    (void)s;
    uint64_t start=gultall_monotonic_time(),last=start,samples=0;
    while(last-start<6000000000ULL) {
        uint64_t next=gultall_monotonic_time();
        if(next<last)return error("clock probe","backwards clock",-1);
        last=next;samples++;
    }
    gultall_wait_result result={0};
    gultall_wait_desc wait={64,1,GULTALL_WAIT_FINITE_DEADLINE,0,0,last+2000000000ULL,PTR(&result),0};
    int64_t r=gultall_process_wait(PTR(&wait));
    uint64_t end=gultall_monotonic_time();
    if(r!=-110||end<wait.deadline_ns)return error("clock probe","deadline",r);
    text("M14 clock PASS elapsed-ns=");number(end-start);text(" samples=");number(samples);text("\n");
    return finish(0);
}

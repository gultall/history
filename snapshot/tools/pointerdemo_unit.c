#include <assert.h>
#include <limits.h>
#include "../payloads/commands/pointerdemo.c"

int main(void) {
    assert(move(8,INT32_MIN,1024)==0);
    assert(move(UINT32_MAX-2,INT32_MAX,UINT32_MAX)==UINT32_MAX-1);
    assert(move(10,-6,20)==4);
    assert(move(0,INT32_MAX,1)==0);

    gultall_seat_entry entry={.source=3,.flags=GULTALL_SEAT_SOURCE_POINTER};
    unsigned char blocked[sizeof entry]={0};
    inventory=(user_buffer){(void*)&entry,sizeof entry,sizeof entry};
    inventory_count=1;
    suppressed=(user_buffer){blocked,sizeof blocked,sizeof blocked};
    unsigned byte=GULTALL_BTN_LEFT/8,bit=1u<<(GULTALL_BTN_LEFT%8);
    gultall_input_event events[]={
        {.source=3,.sequence=4,.time_ns=25,.type=GULTALL_EV_REL,.code=GULTALL_REL_X,.value=INT32_MIN},
        {.source=3,.sequence=4,.time_ns=25,.type=1,.code=GULTALL_BTN_LEFT,.value=1},
        {.source=3,.sequence=4,.time_ns=25}
    };
    keyboard_keys keys={0};
    assert(valid_report(events,3,&keys,3,24));
    assert(!valid_report(events,3,&keys,2,24));
    assert(!valid_report(events,2,&keys,3,24));
    events[0].code=12;
    assert(!valid_report(events,3,&keys,3,24));
    events[0].code=GULTALL_REL_X;
    events[1].value=2;
    assert(!valid_report(events,3,&keys,3,24));
    events[1].value=1;
    assert(fresh_press(&entry,&events[1],GULTALL_BTN_LEFT));

    entry.keys[byte]=bit; blocked[byte]=bit; // SYNC at a loss or handoff.
    assert(!fresh_press(&entry,&events[1],GULTALL_BTN_LEFT));
    events[1].value=0;
    assert(seat_key(&keys,&events[1])==0);
    assert(!entry.keys[byte] && !blocked[byte]);
    events[1].value=1;
    assert(fresh_press(&entry,&events[1],GULTALL_BTN_LEFT));
    assert(seat_key(&keys,&events[1])==0);
    assert(!fresh_press(&entry,&events[1],GULTALL_BTN_LEFT));
    return 0;
}

/* Focused host tests of the exact userspace layout/report validator. */
#include <assert.h>
#define payload_main unused_payload_main
#include "../payloads/keyboard_line.c"
static unsigned tap_key(keyboard_keys *k,unsigned code) {
    unsigned v=keyboard_key(k,code,1); keyboard_key(k,code,0); return v;
}
int main(void) {
    keyboard_keys a={0},b={0};
    assert(tap_key(&a,30)=='a');
    keyboard_key(&a,42,1); assert(tap_key(&a,30)=='A');
    assert(tap_key(&b,30)=='a'); /* independent source */
    keyboard_key(&a,42,0); keyboard_key(&a,58,1);
    assert(a.caps && keyboard_key(&a,58,1)==0 && a.caps);
    assert(keyboard_key(&a,58,2)==0 && a.caps);
    assert(tap_key(&a,30)=='A');
    keyboard_key(&a,42,1); assert(tap_key(&a,30)=='a');
    keyboard_key(&a,42,0); keyboard_key(&a,58,0); tap_key(&a,58);
    assert(!a.caps);
    keyboard_key(&a,30,1); assert(keyboard_key(&a,30,1)==0);
    assert(keyboard_key(&a,30,2)=='a'); keyboard_key(&a,30,0);
    a=(keyboard_keys){0}; a.held[58/8]|=1u<<(58%8); /* lock held at SYNC */
    keyboard_key(&a,58,1); keyboard_key(&a,58,2); assert(!a.caps);
    keyboard_key(&a,58,0); tap_key(&a,58); assert(a.caps);
    a=(keyboard_keys){0}; assert(tap_key(&a,71)==0);
    tap_key(&a,69); assert(tap_key(&a,71)=='7');
    keyboard_key(&a,29,1); assert(tap_key(&a,30)==0); keyboard_key(&a,29,0);
    assert(tap_key(&a,14)==8 && tap_key(&a,28)==10 && tap_key(&a,96)==10);
    source=7; a=(keyboard_keys){0};
    gultall_input_event events[]={
        {100,7,5,1,42,1,0,1}, {100,7,5,1,30,1,0,1}, {100,7,5,0,0,0,0,1}
    };
    assert(!valid_report(events,2,&a,4,99)); /* split report not committed */
    assert(valid_report(events,3,&a,4,99));
    assert(!a.caps && !key_held(&a,42)); /* validation leaves live state alone */
    events[1].source=8; assert(!valid_report(events,3,&a,4,99)); events[1].source=7;
    events[1].sequence=6; assert(!valid_report(events,3,&a,4,99)); events[1].sequence=5;
    events[1].modifiers=0; assert(!valid_report(events,3,&a,4,99)); events[1].modifiers=1;
    assert(!valid_report(events,3,&a,3,99));
    assert(!valid_report(events,3,&a,4,101));
    buffer impossible={0}; assert(!grow(&impossible,UINT64_MAX));
    return 0;
}

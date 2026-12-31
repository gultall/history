#ifndef GULTALL_SEAT_KEYBOARD_H
#define GULTALL_SEAT_KEYBOARD_H
#include "keyboard_layout.h"
#include "user_memory.h"
/* Shared seat snapshot, whole-report validation and translation for shell and
 * pager. State is private to the including consumer's sole continuation; no
 * concurrent calls. Inventory borrows no kernel memory and must be user_free'd
 * on exit. SYNC may grow fallibly; callers discard partial reports and handle
 * failure before using the resulting state. Validation has no live effects. */
static user_buffer inventory;
static user_buffer suppressed;
static uint64_t inventory_count;

static gultall_seat_entry *find_source(uint64_t id) {
    gultall_seat_entry *entries=(void*)inventory.data;
    for(uint64_t i=0;i<inventory_count;i++)
        if(entries[i].source==id)return &entries[i];
    return 0;
}
static int64_t seat_resnapshot(uint64_t handle,keyboard_keys *keys,
                               uint64_t *sequence,uint64_t *time,uint64_t *loss) {
    gultall_seat_state state={.size=80,.version=1};
    uint64_t loss_generation=0;
    int64_t result;
    for(;;) {
        if(!user_grow(&suppressed,inventory.capacity))return -12;
        state.entries=(uint64_t)inventory.data;
        state.entry_capacity=inventory.capacity/sizeof(gultall_seat_entry);
        if(!handle)result=gultall_stdin_sync(&state);
        else result=loss?gultall_seat_sync_with_loss(handle,&state,&loss_generation)
                        :gultall_seat_sync(handle,&state);
        if(result==-34) {
            if(state.entry_count>UINT64_MAX/sizeof(gultall_seat_entry) ||
               !user_grow(&inventory,state.entry_count*sizeof(gultall_seat_entry)))return -12;
            continue;
        }
        if(result==-11)continue;
        break;
    }
    if(result)return result;
    if(state.flags!=2 || state.entry_count>state.entry_capacity ||
       (state.aggregate_modifiers&~255ULL))return -5;
    inventory_count=state.entry_count;
    gultall_seat_entry *entries=(void*)inventory.data;
    for(uint64_t i=0;i<inventory_count;i++)for(unsigned j=0;j<GULTALL_INPUT_KEY_BYTES;j++)suppressed.data[i*sizeof(*entries)+j]=entries[i].keys[j];
    *keys=(keyboard_keys){0};
    *sequence=state.stream_sequence;
    *time=0;
    if(loss)*loss=loss_generation;
    return 0;
}
static inline int64_t seat_synchronize(uint64_t handle,keyboard_keys *keys,
                                       uint64_t *sequence,uint64_t *time) {
    return seat_resnapshot(handle,keys,sequence,time,0);
}
typedef struct {
    bool active;
    uint64_t source, time;
    uint32_t modifiers;
} seat_paste;

/* Only paste-kind input is passed here, at a physical report boundary.
 * All records share the reserved sequence. Cancellation may arrive alone. */
static inline bool seat_paste_record(seat_paste *paste,const gultall_input_event *e,
                                     uint64_t *sequence,uint64_t *time) {
    if(e->type!=GULTALL_EV_PASTE || e->flags || e->modifiers>255 ||
       *sequence==UINT64_MAX || e->sequence!=*sequence+1 || e->time_ns<*time)return false;
    if(paste->active) {
        if(e->source!=paste->source || e->time_ns!=paste->time || e->modifiers!=paste->modifiers)return false;
    } else {
        gultall_seat_entry *entry=find_source(e->source);
        if(!entry || !(entry->flags&GULTALL_SEAT_SOURCE_KEYBOARD))return false;
    }
    switch(e->code) {
    case GULTALL_PASTE_BEGIN:
        if(paste->active || e->value)return false;
        *paste=(seat_paste){true,e->source,e->time_ns,e->modifiers};
        return true;
    case GULTALL_PASTE_SCALAR:
        return paste->active && e->value>0 && e->value<=0x10ffff &&
            (e->value<0xd800 || e->value>0xdfff);
    case GULTALL_PASTE_END:
        if(!paste->active)return false;
        /* fall through */
    case GULTALL_PASTE_CANCEL:
        if(e->value)return false;
        paste->active=false;
        *sequence=e->sequence;
        *time=e->time_ns;
        return true;
    default:
        return false;
    }
}
static bool valid_report(const gultall_input_event *events,uint64_t count,
                         const keyboard_keys *keys,uint64_t sequence,uint64_t time) {
    (void)keys;
    if(!count || sequence==UINT64_MAX || events[0].sequence!=sequence+1 ||
       events[0].time_ns<time)return false;
    gultall_seat_entry *entry=find_source(events[0].source);
    if(!entry)return false;
    uint32_t flags=events[0].flags;
    if(flags && ((entry->flags&GULTALL_SEAT_SOURCE_POINTER) ||
        flags<GULTALL_INPUT_LOCK_STATE || flags>(GULTALL_INPUT_LOCK_STATE|3u)))return false;
    keyboard_keys trial={0};
    for(unsigned j=0;j<GULTALL_INPUT_KEY_BYTES;j++)trial.held[j]=entry->keys[j];
    for(uint64_t i=0;i<count;i++) {
        const gultall_input_event *event=&events[i];
        if(event->source!=entry->source || event->flags!=flags ||
           event->sequence!=events[0].sequence || event->time_ns!=events[0].time_ns)return false;
        if(i+1==count) {
            if(event->type || event->code || event->value)return false;
        } else {
            bool pointer=(entry->flags&GULTALL_SEAT_SOURCE_POINTER)!=0;
            if(event->type==GULTALL_EV_REL) {
                if(!pointer || (event->code!=GULTALL_REL_X && event->code!=GULTALL_REL_Y &&
                                event->code!=GULTALL_REL_WHEEL))return false;
            } else if(event->type==1 && event->code<768 && event->value>=0) {
                if(pointer) {
                    if(event->code<0x110 || event->code>=0x120 || event->value>1)return false;
                } else if(!(entry->flags&GULTALL_SEAT_SOURCE_KEYBOARD) || event->value>2)return false;
                (void)keyboard_key(&trial,event->code,event->value);
            } else return false;
        }
        uint32_t modifiers=0;
        static const unsigned codes[]={42,54,29,97,56,100,125,126};
        gultall_seat_entry *all=(void*)inventory.data;
        for(uint64_t j=0;j<inventory_count;j++) {
            const uint8_t *held=all[j].source==entry->source?trial.held:all[j].keys;
            for(unsigned k=0;k<8;k++)
                if(held[codes[k]/8]&(1u<<(codes[k]%8)))modifiers|=1u<<k;
        }
        if(event->modifiers!=modifiers)return false;
    }
    return true;
}
static uint8_t *seat_suppression(const gultall_seat_entry *entry) {
    return suppressed.data+(entry-(gultall_seat_entry*)inventory.data)*sizeof(*entry);
}
static unsigned seat_report_key(keyboard_keys *locks,const gultall_input_event *event,
                                gultall_seat_entry *entry,uint8_t *suppression) {
    if(event->type!=1)return 0;
    if(entry->flags&GULTALL_SEAT_SOURCE_POINTER) {
        uint8_t *held=&entry->keys[event->code/8];
        unsigned bit=1u<<(event->code%8);
        if(event->value)*held|=bit;
        else {
            *held&=~bit;
            suppression[event->code/8]&=~bit;
        }
        return 0;
    }
    keyboard_keys keys=*locks;
    bool host_locks=(event->flags&GULTALL_INPUT_LOCK_STATE)!=0;
    if(host_locks) {
        locks->caps=(event->flags&GULTALL_LED_CAPS)!=0;
        locks->num=(event->flags&GULTALL_LED_NUM)!=0;
        keys.caps=locks->caps;keys.num=locks->num;
    }
    for(unsigned j=0;j<GULTALL_INPUT_KEY_BYTES;j++)keys.held[j]=entry->keys[j];
    uint8_t *held=&suppression[event->code/8];
    unsigned bit=1u<<(event->code%8);
    bool boundary_held=(*held&bit)!=0;
    unsigned character=keyboard_key_modifiers(&keys,event->code,event->value,event->modifiers);
    if(boundary_held || (host_locks && (event->code==58 || event->code==69))) {
        if(event->value==0)*held&=~bit;
        character=0;keys.caps=locks->caps;keys.num=locks->num;
    }
    for(unsigned j=0;j<GULTALL_INPUT_KEY_BYTES;j++)entry->keys[j]=keys.held[j];
    locks->caps=keys.caps;
    locks->num=keys.num;
    return character;
}
static inline unsigned seat_key(keyboard_keys *locks,const gultall_input_event *event) {
    gultall_seat_entry *entry=find_source(event->source);
    return seat_report_key(locks,event,entry,seat_suppression(entry));
}
#endif

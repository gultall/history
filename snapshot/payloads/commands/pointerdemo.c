#include "common.h"
#include "../seat_keyboard.h"

typedef struct { uint32_t x,y; bool clicked; } cursor;
typedef struct {
    uint64_t handle,mapping_bytes;
    gultall_graphics_info mode;
    uint32_t *pixels;
} display;

static uint32_t move(uint32_t position,int32_t delta,uint32_t span) {
    int64_t next=(int64_t)position+delta;
    if(next<0)return 0;
    if((uint64_t)next>=span)return span-1;
    return (uint32_t)next;
}

static int64_t discover(void) {
    enum { DEV_PREFIX_BYTES = sizeof("/dev/") - 1 };
    int64_t dir=open_path("/dev",GULTALL_FS_DIRECTORY,GULTALL_FS_ENUMERATE);
    if(dir<0)return dir;
    user_buffer path={0};
    int64_t result=-12;
    if(!user_append(&path,"/dev/",DEV_PREFIX_BYTES))goto done;
    for(uint64_t cookie=0;;) {
        gultall_fs_entry e={0};
        gultall_fs_enumerate_desc d={64,1,0,dir,cookie,PTR(path.data+DEV_PREFIX_BYTES),path.capacity-DEV_PREFIX_BYTES,PTR(&e)};
        result=gultall_fs_enumerate(PTR(&d));
        if(result==-34) {
            if(path.capacity<=UINT64_MAX/2 && user_grow(&path,path.capacity*2))continue;
            result=-12;break;
        }
        if(result<=0){if(!result)result=-19;break;}
        if(e.next_cookie<=cookie || e.name_bytes>path.capacity-DEV_PREFIX_BYTES){result=-5;break;}
        cookie=e.next_cookie;
        if(e.kind!=GULTALL_FS_DEVICE_KIND)continue;
        gultall_fs_open_desc open={48,1,0,PTR(path.data),DEV_PREFIX_BYTES+e.name_bytes,
            GULTALL_FS_METADATA|GULTALL_FS_WRITE|GULTALL_FS_CONTROL};
        int64_t h=gultall_fs_open(PTR(&open));
        if(h==-2 || h==-13 || h==-19)continue;
        if(h<0){result=h;break;}
        gultall_graphics_info info={.size=72,.version=1};
        result=gultall_graphics_get_info(h,&info);
        if(result==0 && info.connected){result=h;break;}
        gultall_handle_close(h);
        if(result!=0 && result!=-25)break;
    }
done:
    user_free(&path);
    gultall_handle_close(dir);
    return result;
}

static void draw(uint32_t *pixels,uint32_t width,uint32_t height,const cursor *c) {
    uint32_t left=width/4,top=height/4,right=width-left,bottom=height-top;
    uint32_t color=c->clicked?0x00f0a241:0x002f9f9a;
    for(uint32_t y=0;y<height;y++) {
        for(uint32_t x=0;x<width;x++) {
            uint32_t p=((x/32)^(y/32))&1?0x001a2740:0x00162238;
            if(x>=left && x<right && y>=top && y<bottom) {
                p=color;
                if(y-top<4 || x-left<4 || right-x<=4 || bottom-y<=4)p=0x00dce9e9;
            }
            // A software arrow anchored at (x,y), clipped by the frame loop.
            if(x>=c->x && y>=c->y) {
                uint32_t dx=x-c->x,dy=y-c->y;
                if(dy<20 && dx<=dy/2) {
                    p=dx==0 || dx==dy/2 || dy==19?0x000c1520:0x00ffffff;
                }
            }
            *pixels++=p;
        }
    }
}

static int64_t release_display(display *d) {
    int64_t result=gultall_graphics_release(d->handle);
    if(d->pixels) {
        int64_t unmapped=gultall_release(PTR(d->pixels),d->mapping_bytes);
        d->pixels=0;
        if(!result)result=unmapped;
    }
    return result;
}

static int64_t prepare_display(display *d,cursor *c,bool center) {
    gultall_graphics_info mode={.size=72,.version=1};
    int64_t result=gultall_graphics_get_info(d->handle,&mode);
    if(result<0)return result;
    result=gultall_graphics_acquire(d->handle);
    if(result<0)return result;
    // The snapshot and acquisition can straddle a configuration change.
    // PRESENT checks the sampled generation before consuming the frame.
    if(!mode.connected)return -11;
    if(mode.format!=GULTALL_GRAPHICS_BGRX || !mode.width || mode.width>UINT32_MAX ||
       !mode.height || mode.height>UINT32_MAX || mode.stride!=mode.width*4 ||
       mode.height>UINT64_MAX/mode.stride || mode.frame_bytes!=mode.stride*mode.height ||
       mode.frame_bytes>UINT64_MAX-4095)return -5;
    uint64_t bytes=(mode.frame_bytes+4095)&~4095ULL;
    int64_t address=gultall_allocate(0,bytes,3);
    if(address<0)return address;
    d->pixels=(void*)(uint64_t)address;
    d->mapping_bytes=bytes;
    d->mode=mode;
    if(center) {
        c->x=(uint32_t)mode.width/2;
        c->y=(uint32_t)mode.height/2;
    } else {
        c->x=move(c->x,0,(uint32_t)mode.width);
        c->y=move(c->y,0,(uint32_t)mode.height);
    }
    return 0;
}

static int64_t paint(display *d,cursor *c,bool center) {
    bool refreshing=false;
    uint64_t started=0;
    for(;;) {
        cursor placed=*c;
        int64_t result=d->pixels?0:prepare_display(d,&placed,center);
        if(!result) {
            draw(d->pixels,(uint32_t)d->mode.width,(uint32_t)d->mode.height,&placed);
            gultall_graphics_present_desc frame={
                48,1,d->mode.generation,PTR(d->pixels),d->mode.frame_bytes,0
            };
            result=gultall_graphics_present(d->handle,&frame);
        }
        if(result==-11) {
            result=release_display(d);
            if(result<0)return result;
        } else if(result!=-16 || !refreshing) {
            if(!result) {
                *c=placed;
                if(refreshing && (!text("pointerdemo: display refreshed\n")||!flush()))return -5;
            }
            return result;
        }

        // Retiring leases and an outstanding mode query can delay acquisition.
        // Wait briefly between attempts and report persistent failure.
        uint64_t now=gultall_monotonic_time();
        if(!refreshing){started=now;refreshing=true;}
        if(now-started>=3000000000ULL)return -11;
        gultall_wait_result wait_result={0};
        gultall_wait_desc wait={64,1,1,0,0,now+10000000ULL,PTR(&wait_result),0};
        result=gultall_process_wait(PTR(&wait));
        if(result!=-110)return result<0?result:-5;
    }
}

static bool fresh_press(const gultall_seat_entry *entry,const gultall_input_event *event,unsigned code) {
    unsigned byte=code/8,bit=1u<<(code%8);
    uint64_t index=(uint64_t)(entry-(const gultall_seat_entry*)inventory.data)*sizeof(*entry)+byte;
    return event->type==1 && event->code==code && event->value==1 &&
        !(entry->keys[byte]&bit) && !(suppressed.data[index]&bit);
}

static int64_t run(uint64_t seat,display *d) {
    gultall_seat_info info={.size=64,.version=1};
    int64_t result=gultall_seat_get_info(seat,&info);
    if(result<0)return result;
    user_buffer report={0};
    if(info.record_bytes!=sizeof(gultall_input_event) || !info.capacity ||
       info.capacity>UINT64_MAX/sizeof(gultall_input_event))return -5;
    if(!user_grow(&report,info.capacity*sizeof(gultall_input_event)))return -12;
    cursor c={0};
    seat_paste paste={0};
    keyboard_keys keys={0};
    uint64_t sequence=0,time=0,used=0;
    bool logged_pointer=false;
    result=seat_synchronize(seat,&keys,&sequence,&time);
    if(result<0)goto done;
    result=paint(d,&c,true);
    if(result<0)goto done;
    if(!text("pointerdemo: move or click on QEMU's display1 tab.\n"
             "In GTK, first click inside the scene to capture the mouse.\n"
             "Move the mouse to steer the pointer. Left-click again to change the panel color.\n"
             "Press Esc to exit. Ctrl+Alt+G releases QEMU's mouse capture.\n")||!flush()){
        result=-5;goto done;
    }
#ifdef GULTALL_M16_TESTS
    bool split_fixture=(gultall_raw(0x160,2,0,0)&1)!=0;
    if(split_fixture)gultall_raw(0x160,3,1,0);
#endif
    for(;;) {
        gultall_input_event event;
        gultall_fs_io_desc io={56,1,0,seat,PTR(&event),sizeof event,0};
        result=gultall_fs_read(PTR(&io));
        if(result==-75)goto sync;
        if(result==-11)continue;
        if(result!=sizeof event){if(result>=0)result=-5;goto done;}
        if(event.type==GULTALL_EV_PASTE) {
            if(used || !seat_paste_record(&paste,&event,&sequence,&time))goto sync;
            continue;
        }
        if(paste.active)goto sync;
        if(used==info.capacity)goto sync;
        gultall_input_event *events=(void*)report.data;
        events[used++]=event;
        if(event.type || event.code)continue;
        if(!valid_report(events,used,&keys,sequence,time))goto sync;
        gultall_seat_entry *entry=find_source(event.source);
        bool pointer=(entry->flags&GULTALL_SEAT_SOURCE_POINTER)!=0;
        cursor before=c;
        for(uint64_t i=0;i+1<used;i++) {
            const gultall_input_event *e=&events[i];
            if(pointer) {
                if(e->type==GULTALL_EV_REL && e->code==GULTALL_REL_X)c.x=move(c.x,e->value,(uint32_t)d->mode.width);
                if(e->type==GULTALL_EV_REL && e->code==GULTALL_REL_Y)c.y=move(c.y,e->value,(uint32_t)d->mode.height);
                if(fresh_press(entry,e,GULTALL_BTN_LEFT))c.clicked=!c.clicked;
            }
            bool escape=!pointer && fresh_press(entry,e,1); // Native Escape key.
            (void)seat_key(&keys,e);
            if(escape) {
                result=(text("pointerdemo: exit source=")&&number(event.source)&&text("\n")&&flush())?0:-5;
                goto done;
            }
        }
        if(pointer && !logged_pointer) {
            logged_pointer=true;
            if(!text("pointerdemo: pointer source=")||!number(event.source)||!text("\n")||!flush()){
                result=-5;goto done;
            }
        }
        sequence=event.sequence;time=event.time_ns;used=0;
        if(c.x!=before.x || c.y!=before.y || c.clicked!=before.clicked) {
            result=paint(d,&c,false);
            if(result<0)goto done;
        }
        continue;
sync:
        paste.active=false;
        used=0;
        result=seat_synchronize(seat,&keys,&sequence,&time);
        if(result<0)goto done;
#ifdef GULTALL_M16_TESTS
        if(split_fixture) {
            split_fixture=false;
            gultall_seat_entry *entries=(void*)inventory.data;
            bool held=false;
            for(uint64_t i=0;i<inventory_count;i++)
                if((entries[i].flags&GULTALL_SEAT_SOURCE_POINTER) &&
                   (entries[i].keys[GULTALL_BTN_LEFT/8]&(1u<<(GULTALL_BTN_LEFT%8))))held=true;
            if(!held){result=-5;goto done;}
            if(!text("M16 split report resynchronized with held button\n")||!flush()){
                result=-5;goto done;
            }
        }
#endif
    }
done:
    user_free(&report);
    user_free(&inventory);
    user_free(&suppressed);
    return result;
}

int payload_main(const gultall_startup *startup) {
    uint64_t seat=gultall_console_input(startup);
    int64_t graphics=discover();
    int64_t result=graphics;
    const char *where="graphics discovery";
    if(!seat){result=-13;where="foreground input";goto done;}
    if(graphics<0)goto done;
    display d={.handle=graphics};
    where="presentation or input";
    result=run(seat,&d);
    int64_t released=release_display(&d);
    if(result==0 && released<0){result=released;where="display release";}
done:
    if(graphics>=0)gultall_handle_close(graphics);
    if(result<0)error("pointerdemo",where,result);
    if(seat) {
        int64_t r=gultall_console_session(4,seat,0,0);
        if(r<0)return error("pointerdemo","console release",r);
    }
    return result<0;
}

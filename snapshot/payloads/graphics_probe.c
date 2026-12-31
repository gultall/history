/* Native M16 probe. Kernel controls only suspend or fail real operations. */
#include "commands/common.h"
#include <stdatomic.h>
#define DEVICE_RIGHTS (GULTALL_FS_METADATA|GULTALL_FS_WRITE|GULTALL_FS_CONTROL)
#define COPY 8
#define RETIRE 4
#define UPLOAD 2

static void verify(bool ok,unsigned line) {
    if(ok)return;
    text("GRAPHICS C FAIL line=");number(line);text("\n");flush();
    gultall_exit_status(91);
}
#define check(value) verify((value),__LINE__)
static int64_t fixture(uint64_t operation,uint64_t a,uint64_t b) {
    return gultall_raw(0x160,operation,a,b);
}
static void wait_stage(uint64_t stage) {
    uint64_t deadline=gultall_monotonic_time()+5000000000ULL;
    while((fixture(2,0,0)&stage)==0)check(gultall_monotonic_time()<deadline);
}
static void resize(uint64_t device) { check(fixture(4,device,0)==0); }
static uint64_t device_id(const char *path) {
    uint64_t id=0;
    for(const char *p=path+18;*p;p++){
        unsigned v=*p<='9'?*p-'0':*p-'a'+10;
        check(v<16);id=id*16+v;
    }
    return id;
}
static gultall_graphics_info mode(uint64_t h) {
    gultall_graphics_info m={.size=72,.version=1};
    check(gultall_graphics_get_info(h,&m)==0 && m.connected && m.format==GULTALL_GRAPHICS_BGRX);
    check(m.width && m.height && m.stride==m.width*4 && m.frame_bytes==m.stride*m.height);
    return m;
}
static uint64_t mapped(uint64_t bytes) {
    check(bytes<=UINT64_MAX-4095);
    return (bytes+4095)&~4095ULL;
}
static gultall_graphics_present_desc frame(gultall_graphics_info m,uint32_t color) {
    int64_t address=gultall_allocate(0,mapped(m.frame_bytes),3);check(address>0);
    uint32_t *data=(void*)(uint64_t)address;
    for(uint64_t i=0;i<m.frame_bytes/4;i++)data[i]=color;
    return (gultall_graphics_present_desc){48,1,m.generation,address,m.frame_bytes,0};
}
static void solid(gultall_graphics_present_desc *d,uint32_t color) {
    uint32_t *pixel=(void*)d->pixels;
    for(uint64_t i=0;i<d->frame_bytes/4;i++)pixel[i]=color;
}
static void wait_child(uint64_t child) {
    gultall_wait_result result={0};
    gultall_wait_desc d={64,1,0,PTR(&child),1,0,PTR(&result),0};
    check(gultall_process_wait(PTR(&d))==0 && result.kind==1 && !result.status);
    check(gultall_handle_close(child)==0);
}
static uint64_t launch(const char *role,uint64_t graphics) {
    const char *binary="/tests/graphics_probe";
    gultall_arg args[]={{PTR(binary),user_strlen(binary)},{PTR(role),user_strlen(role)}};
    gultall_attachment grant={graphics,DEVICE_RIGHTS};
    gultall_spawn_environment_desc d={sizeof d,2,0,PTR(binary),user_strlen(binary),PTR(args),2,PTR(&grant),1, 0, 0};
    int64_t child=gultall_process_spawn(PTR(&d));check(child>0);
    return child;
}
static uint64_t thread_handle;
static gultall_graphics_present_desc thread_frame;
static _Atomic int64_t present_result,unmap_result;
static _Atomic unsigned presentations;
static _Atomic bool unmap_start;

__attribute__((used,noinline)) static void present_worker(void) {
    atomic_store(&present_result,gultall_graphics_present(thread_handle,&thread_frame));
    atomic_fetch_add(&presentations,1);
}
__attribute__((used,noinline)) static void unmap_worker(void) {
    while(!atomic_load(&unmap_start))__asm__ volatile("pause");
    atomic_store(&unmap_result,gultall_release(thread_frame.pixels,mapped(thread_frame.frame_bytes)));
}
#define WORKER_ENTRY(name) \
__attribute__((naked)) static void name##_entry(void) { \
    __asm__ volatile("call " #name "_worker\nmov $7,%eax\nxor %edi,%edi\nsyscall\nud2"); \
}
WORKER_ENTRY(present)
WORKER_ENTRY(unmap)
static uint64_t launch_thread(void (*entry)(void)) {
    gultall_thread_desc d={48,1,0,PTR(entry),0,4096};
    int64_t handle=gultall_thread_create(PTR(&d));check(handle>0);
    return handle;
}
static void join(uint64_t handle) { check(gultall_thread_join(handle)==0);check(gultall_handle_close(handle)==0); }
static void ready(uint64_t seat,const char *message) {
    gultall_seat_entry entries[8];
    gultall_seat_state state={.size=80,.version=1,.entries=PTR(entries),.entry_capacity=8};
    check(gultall_seat_sync(seat,&state)==0);
    text(message);text("\n");check(flush());
    for(;;) {
        gultall_input_event e;
        gultall_fs_io_desc io={56,1,0,seat,PTR(&e),sizeof e,0};
        check(gultall_fs_read(PTR(&io))==sizeof e);
        if(e.type==1 && e.code==57 && e.value==1)return;
    }
}
static void acquire_wait(uint64_t handle) {
    uint64_t deadline=gultall_monotonic_time()+5000000000ULL;
    for(;;) {
        int64_t result=gultall_graphics_acquire(handle);
        if(!result)return;
        check((result==-16 || result==-11) && gultall_monotonic_time()<deadline);
    }
}
static void allocation_sweep(uint64_t a) {
    /* Init is supervising the suspended shell. Earlier foreground probes may
     * still have queued cleanup, so finish it before sampling. With host input
     * paused, this single-threaded probe is the sole allocator during funding.
     */
    check(fixture(9,0,0)==0);
    for(uint64_t budget=0;;budget++){
        uint64_t frames_before=fixture(0,0,0), slots_before=gultall_raw(0x15e,6,0,0);
        check(gultall_raw(0x15e,10,budget,0)==0);
        int64_t result=gultall_graphics_acquire(a);
        check(gultall_raw(0x15e,11,0,0)==0);
        if(!result){
            text("GRAPHICS funding sweep PASS failure-sites=");number(budget);text("\n");check(flush());
            return;
        }
        uint64_t frames_after=fixture(0,0,0), slots_after=gultall_raw(0x15e,6,0,0);
        text("GRAPHICS funding budget=");number(budget);text(" errno=");
        if(result<0){text("-");}
        number(result<0?0-(uint64_t)result:(uint64_t)result);
        text(" free-frames=");number(frames_before);text("->");number(frames_after);
        text(" live-slots=");number(slots_before);text("->");number(slots_after);text("\n");check(flush());
        check(result==-12 && frames_after==frames_before && slots_after==slots_before);
    }
}

static void descriptors(const char *path,uint64_t a,const gultall_graphics_info *m,
                        const gultall_graphics_present_desc *d) {
    int64_t read=open_path(path,0,GULTALL_FS_METADATA|GULTALL_FS_READ);check(read>0);
    gultall_graphics_info got=mode(read);
    check(got.generation==m->generation&&got.width==m->width);
    check(gultall_graphics_acquire(read)==-13 && gultall_graphics_release(read)==-13);
    check(gultall_graphics_present(read,d)==-13);
    check(gultall_graphics_acquire(0)==-9);
    check(gultall_ioctl(a,0x399,1)==-25);
    check(gultall_ioctl(a,GULTALL_GRAPHICS_INFO,1)==-14);
    check(gultall_ioctl(a,GULTALL_GRAPHICS_ACQUIRE,1)==-22);
    got.size=8;check(gultall_graphics_get_info(a,&got)==-22);
    got.size=72;got.version=2;check(gultall_graphics_get_info(a,&got)==-95);
    uint64_t out=0;
    gultall_fs_io_desc io={56,1,0,read,PTR(&out),sizeof out,0};
    check(gultall_fs_read(PTR(&io))==-95);
    io.offset=1;check(gultall_fs_read(PTR(&io))==-29);
    check(gultall_handle_close(read)==0);
    gultall_graphics_present_desc bad=*d;
    bad.flags=1;check(gultall_graphics_present(a,&bad)==-22);
    bad=*d;bad.generation++;check(gultall_graphics_present(a,&bad)==-11);
    bad=*d;bad.frame_bytes--;check(gultall_graphics_present(a,&bad)==-22);
    bad=*d;bad.pixels+=m->frame_bytes-4;check(gultall_graphics_present(a,&bad)==-14);
    check(gultall_graphics_present(a,d)==0);
    gultall_graphics_present_region_desc region={*d,4,2,13,5};
    region.frame.size=64;
    check(gultall_graphics_present_region(a,&region)==0);
    region.x=UINT32_MAX;
    check(gultall_graphics_present_region(a,&region)==-22);
    region.x=4;region.width=0;
    check(gultall_graphics_present_region(a,&region)==-22);
    region.width=13;region.frame.pixels+=m->frame_bytes-4;
    check(gultall_graphics_present_region(a,&region)==-14);

}

int payload_main(const gultall_startup *startup) {
    const char *const *args=(const void*)startup->argv;
    check(startup->argc>=2);
    const char *role=args[1];
    if(user_equal(role,"arm"))return fixture(1,1,0)!=0;
    if(user_equal(role,"shared") || user_equal(role,"cancel")) {
        uint64_t h=gultall_grant(startup,0);check(h);
        gultall_graphics_present_desc d=frame(mode(h),0x00825831);
        if(user_equal(role,"shared")){
            check(gultall_graphics_present(h,&d)==0);
            return 0;
        }
        thread_handle=h;thread_frame=d;
        launch_thread(present_entry);
        wait_stage(UPLOAD);
        gultall_exit_status(0);
    }
    check(startup->argc>=3);
    const char *path=args[2];
    uint64_t id=device_id(path);
    if(user_equal(role,"refresh"))return fixture(7,id,0)!=0;
    int64_t a=open_path(path,0,DEVICE_RIGHTS),b=open_path(path,0,DEVICE_RIGHTS);
    check(a>0 && b>0);
    gultall_graphics_info m=mode(a);
    gultall_graphics_present_desc d=frame(m,0x000066aa);
    if(user_equal(role,"crash")) {
        check(gultall_graphics_acquire(a)==0 && gultall_graphics_present(a,&d)==0);
        text("GRAPHICS intentional foreground fault\n");flush();
        __asm__ volatile("ud2");
        __builtin_unreachable();
    }
    if(user_equal(role,"malformed") || user_equal(role,"timeout")){
        bool timeout=user_equal(role,"timeout");
        check(gultall_graphics_acquire(a)==0);
        check(fixture(5,id,timeout?2:1)==0);
        check(gultall_graphics_present(a,&d)==(timeout?-110:-5));
        gultall_graphics_info offline={.size=72,.version=1};
        check(gultall_graphics_get_info(a,&offline)==0 && !offline.connected);
        check(gultall_graphics_acquire(b)==-19);
        text(timeout?"GRAPHICS timeout ABI PASS\n":"GRAPHICS malformed ABI PASS\n");flush();
        return 0;
    }

    check(user_equal(role,"leases"));
    allocation_sweep(a);
    check(gultall_graphics_acquire(b)==-16);
    descriptors(path,a,&m,&d);
    wait_child(launch("shared",a));
    text("GRAPHICS descriptors/shared-open PASS\n");flush();

    if(startup->argc==4) {
        int64_t other=open_path(args[3],0,DEVICE_RIGHTS);check(other>0);
        gultall_graphics_present_desc second=frame(mode(other),0x00412719);
        check(gultall_graphics_acquire(other)==0);
        thread_handle=a;thread_frame=d;
        check(fixture(1,UPLOAD,0)==0);
        uint64_t first=launch_thread(present_entry);
        wait_stage(UPLOAD);
        uint64_t second_same_open=launch_thread(present_entry);
        check(gultall_graphics_present(other,&second)==0);
        check(atomic_load(&presentations)==0);
        check(fixture(3,UPLOAD,0)==0);
        join(first);join(second_same_open);
        check(atomic_load(&present_result)==0 && atomic_load(&presentations)==2);
        check(gultall_graphics_release(other)==0 && gultall_handle_close(other)==0);
        check(gultall_release(second.pixels,mapped(second.frame_bytes))==0);
        text("GRAPHICS same-open order/independent adapter PASS\n");flush();
    }

    // The unmap must finish while the worker is waiting on the submitted
    // transfer. It cannot remove storage during the reserved full-frame copy.
    thread_handle=a;
    thread_frame=frame(m,0x00332211);
    uint64_t unmap=launch_thread(unmap_entry);
    check(fixture(1,COPY|UPLOAD,0)==0);
    uint64_t submit=launch_thread(present_entry);
    wait_stage(COPY);
    atomic_store(&unmap_start,true);
    uint64_t deadline=gultall_monotonic_time()+5000000000ULL;
    while(fixture(6,0,0)==0)check(gultall_monotonic_time()<deadline);
    check(fixture(3,COPY,0)==0);
    wait_stage(UPLOAD);
    join(unmap);
    check(atomic_load(&unmap_result)==0);
    check(fixture(3,UPLOAD,0)==0);
    join(submit);
    check(atomic_load(&present_result)==0);
    text("GRAPHICS VM guard released before device wait PASS\n");flush();

    // Invalidate the first lease while a real transfer is in flight. A second
    // open must remain excluded through fenced retirement.
    thread_frame=d;
    check(fixture(1,UPLOAD|RETIRE,0)==0);
    submit=launch_thread(present_entry);
    wait_stage(UPLOAD);
    resize(id);
    check(gultall_graphics_acquire(b)==-16);
    check(fixture(3,UPLOAD,0)==0);
    wait_stage(RETIRE);
    check(gultall_graphics_acquire(b)==-16);
    check(fixture(3,RETIRE,0)==0);
    join(submit);
    check(atomic_load(&present_result)==-11);
    acquire_wait(b);
    gultall_graphics_info current=mode(b);check(current.generation!=m.generation);
    check(gultall_graphics_present(a,&d)==-11);
    d.generation=current.generation;
    solid(&d,0x00199344);
    check(gultall_graphics_present(b,&d)==0);
    uint64_t seat=gultall_console_input(startup);check(seat);
    ready(seat,"GRAPHICS new lease frame ready");
    check(gultall_graphics_release(a)==0 && gultall_handle_close(a)==0);
    ready(seat,"GRAPHICS stale open retired");
    solid(&d,0x004389c1);
    check(gultall_graphics_present(b,&d)==0);
    ready(seat,"GRAPHICS second new lease frame ready");

    // A shared owner exits with a real present parked and its last open pin
    // dropped. Its syscall wait must unwind even while the GPU remains paused.
    int64_t next=open_path(path,0,DEVICE_RIGHTS);check(next>0);
    check(fixture(1,UPLOAD,0)==0);
    uint64_t child=launch("cancel",b);
    check(gultall_handle_close(b)==0);
    wait_stage(UPLOAD);
    wait_child(child);
    check(gultall_graphics_acquire(next)==-16);
    check(fixture(3,UPLOAD,0)==0);
    acquire_wait(next);
    text("GRAPHICS cancelled present and last-close recovery PASS\n");flush();

    check(gultall_raw(0x15e,16,0,0)==0);
    check(fixture(0,0,0)==0);
    check(gultall_graphics_release(next)==0);
    check(fixture(0,0,0)>0);
    check(gultall_raw(0x15e,17,0,0)==0);
    check(gultall_handle_close(next)==0);
    check(gultall_release(d.pixels,mapped(d.frame_bytes))==0);
    text("GRAPHICS C PASS release-at-zero-free=1\n");flush();
    return 0;
}

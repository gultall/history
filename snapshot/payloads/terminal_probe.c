/* Graphical Terminal guest fixture. It uses ordinary console calls as a foreground program
 * and also hosts private sessions to exercise control and teardown failures. */
#include "commands/common.h"

static const char path[]="/tests/terminal_probe";

static int geometry(const char *prefix) {
    int64_t columns=gultall_console_control(1),rows=gultall_console_control(2);
    if(columns<=0||rows<=0||gultall_console_control(3)!=GULTALL_CONSOLE_FEATURE_ANSI)return 1;
    text(prefix);number((uint64_t)columns);text(" X ");number((uint64_t)rows);text("\n");
    return flush()?0:1;
}

static int64_t spawn(uint64_t root,const char *mode) {
    gultall_arg args[]={{PTR(path),sizeof path-1},{PTR(mode),user_strlen(mode)}};
    gultall_spawn_console_desc desc={
        {128,3,0,PTR(path),sizeof path-1,PTR(args),2,0,0,0,0},
        root,63,UINT64_MAX,0,0
    };
    return gultall_process_spawn(PTR(&desc));
}

static int64_t wait_until(uint64_t child,uint64_t delay,gultall_wait_result *output) {
    gultall_wait_desc desc={64,1,1,PTR(&child),1,gultall_monotonic_time()+delay,PTR(output),0};
    return gultall_process_wait(PTR(&desc));
}

static int64_t write_endpoint(uint64_t h,const void *bytes,uint64_t len) {
    gultall_fs_io_desc desc={56,1,0,h,PTR(bytes),len,0};
    return gultall_fs_write(PTR(&desc));
}

static int64_t drain(uint64_t h,void *buffer) {
    return gultall_console_session(GULTALL_CONSOLE_HOST_DRAIN,h,PTR(buffer),0);
}

#define REQUIRE(x) do { if(!(x))return error("terminal probe","line",__LINE__); } while(0)

static int host_probe(void) {
    uint8_t buffer[GULTALL_CONSOLE_HOST_OUTPUT_BYTES];
    int64_t a=gultall_console_session(GULTALL_CONSOLE_HOST_CREATE,0,gultall_console_geometry(9,4),0);
    int64_t b=gultall_console_session(GULTALL_CONSOLE_HOST_CREATE,0,gultall_console_geometry(7,3),0);
    REQUIRE(a>0&&b>0);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_CREATE,0,0,0)==-22);
    REQUIRE(gultall_console_session(2,a,0,127)==-22);
    int64_t ar=gultall_console_session(2,a,0,63),br=gultall_console_session(2,b,0,63);
    REQUIRE(ar>0&&br>0);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_RESIZE,a,gultall_console_geometry(12,8),0)==0);
    REQUIRE(gultall_ioctl(ar,1,0)==12&&gultall_ioctl(ar,2,0)==8);
    REQUIRE(gultall_ioctl(br,1,0)==7&&gultall_ioctl(br,2,0)==3);
    REQUIRE(gultall_ioctl(ar,3,0)==0&&gultall_ioctl(br,3,0)==0);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,ar,gultall_console_key(30,1),0)==-9);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,a,gultall_console_key(768,1),0)==-22);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,a,gultall_console_key(42,1),0)==0);
    gultall_seat_entry keyboard;
    gultall_seat_state state={80,1,PTR(&keyboard),1,0,0,0,0,0,0};
    REQUIRE(gultall_seat_sync(ar,&state)==0&&state.entry_count==1&&state.aggregate_modifiers==1);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_RESET_KEYS,a,0,0)==0);
    // Synchronization describes the unread boundary. Resetting host keys
    // queues a release and the reader must consume it to advance the boundary.
    REQUIRE(gultall_seat_sync(ar,&state)==0&&state.aggregate_modifiers==1);
    gultall_input_event keys[2];
    gultall_fs_io_desc read={56,1,0,ar,PTR(keys),sizeof keys,0};
    REQUIRE(gultall_fs_read(PTR(&read))==sizeof keys&&keys[0].code==42&&keys[0].value==0&&
            !keys[1].type&&!keys[1].code);
    REQUIRE(gultall_seat_sync(ar,&state)==0&&state.aggregate_modifiers==0);
    REQUIRE(gultall_console_host_set_locks(ar,0)==-9);
    REQUIRE(gultall_console_host_set_locks(a,8)==-22);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_SET_LOCKS,a,0,1)==-22);
    REQUIRE(gultall_console_host_set_locks(a,GULTALL_LED_CAPS|GULTALL_LED_NUM)==0);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,a,gultall_console_key(30,1),0)==0);
    REQUIRE(gultall_console_host_set_locks(a,0)==0);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_RESET_KEYS,a,0,0)==0);
    REQUIRE(gultall_fs_read(PTR(&read))==sizeof keys&&keys[0].code==30&&keys[0].value==1&&
            keys[0].flags==(GULTALL_INPUT_LOCK_STATE|3u)&&keys[1].flags==keys[0].flags);
    REQUIRE(gultall_fs_read(PTR(&read))==sizeof keys&&keys[0].code==30&&keys[0].value==0&&
            keys[0].flags==GULTALL_INPUT_LOCK_STATE&&keys[1].flags==keys[0].flags);
    REQUIRE(drain(b,buffer)==-11);
    REQUIRE(write_endpoint(ar,"a",1)==1&&gultall_ioctl(ar,0,0)==0&&write_endpoint(ar,"b",1)==1);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_WAIT_OUTPUT,a,0,0)==0);
    REQUIRE(drain(a,0)==-14);
    REQUIRE(drain(a,buffer)==1&&buffer[0]=='a');
    REQUIRE(drain(a,buffer)==0&&buffer[0]=='a');
    REQUIRE(drain(a,buffer)==1&&buffer[0]=='b');
    REQUIRE(drain(a,buffer)==-11);
    REQUIRE(write_endpoint(ar,buffer,0)==0&&drain(a,buffer)==-11);

    /* Prefill the funded queue, then start a writer that can only finish
     * after the host drains. Its marker must follow every prefilled record. */
    for(unsigned i=0;i<16;i++)REQUIRE(write_endpoint(ar,"x",1)==1);
    int64_t child=spawn(ar,"writer");
    REQUIRE(child>0);
    gultall_wait_result result={0};
    REQUIRE(wait_until(child,50000000,&result)==-110);
    REQUIRE(drain(a,0)==-14);
    REQUIRE(wait_until(child,50000000,&result)==-110);
    REQUIRE(drain(a,buffer)==1&&buffer[0]=='x');
    REQUIRE(wait_until(child,2000000000,&result)==0);
    REQUIRE(result.kind==GULTALL_PROCESS_EXITED&&result.status==0);
    for(unsigned i=1;i<16;i++)REQUIRE(drain(a,buffer)==1&&buffer[0]=='x');
    REQUIRE(drain(a,buffer)==1&&buffer[0]=='w');
    int64_t controller=gultall_console_session(6,child,0,0);
    REQUIRE(controller>0&&gultall_handle_close(controller)==0&&gultall_handle_close(child)==0);

    /* A released borrower no longer appears in the live input chain but is
     * still owned by the session. Closing its host must terminate it. */
    child=spawn(ar,"release");
    REQUIRE(child>0);
    uint64_t deadline=gultall_monotonic_time()+2000000000;
    int64_t received;
    do {received=drain(a,buffer);} while(received==-11&&gultall_monotonic_time()<deadline);
    REQUIRE(received==1&&buffer[0]=='r');
    REQUIRE(gultall_console_session(9,a,0,0)==0);
    REQUIRE(wait_until(child,2000000000,&result)==0&&result.kind==GULTALL_PROCESS_TERMINATED);
    REQUIRE(drain(a,buffer)==-13&&write_endpoint(ar,"a",1)==-13);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_WAIT_OUTPUT,a,0,0)==-13);
    REQUIRE(gultall_ioctl(br,1,0)==7);

    /* Closing the host with a full FIFO must also retire the blocked writer. */
    for(unsigned i=0;i<16;i++)REQUIRE(write_endpoint(br,"x",1)==1);
    child=spawn(br,"cancel-writer");
    REQUIRE(child>0&&wait_until(child,50000000,&result)==-110);
    REQUIRE(gultall_handle_close(b)==0&&write_endpoint(br,"b",1)==-13);
    REQUIRE(wait_until(child,2000000000,&result)==0&&result.kind==GULTALL_PROCESS_TERMINATED);
    text("CONSOLE CHECKS PASS\n");
    return flush()?0:1;
}

static int ansi_host_probe(void) {
    uint8_t buffer[GULTALL_CONSOLE_HOST_OUTPUT_BYTES];
    const uint64_t size=gultall_console_geometry(9,4);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_CREATE,0,size,2)==-22);
    int64_t host=gultall_console_session(GULTALL_CONSOLE_HOST_CREATE,0,size,GULTALL_CONSOLE_FEATURE_ANSI);
    REQUIRE(host>0);
    int64_t root=gultall_console_session(2,host,0,63);
    REQUIRE(root>0&&gultall_ioctl(root,3,0)==GULTALL_CONSOLE_FEATURE_ANSI);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_WAIT_OUTPUT,host,0,0)==0);
    buffer[0]='?';
    REQUIRE(drain(host,0)==-14&&drain(host,buffer)==GULTALL_CONSOLE_HOST_DRAIN_RESET&&buffer[0]=='?');
    for(unsigned i=0;i<16;i++)REQUIRE(write_endpoint(root,"x",1)==1);
    REQUIRE(gultall_console_session(8,host,0,0)==0&&gultall_console_session(8,host,0,0)==0);
    REQUIRE(drain(host,buffer)==1&&buffer[0]=='x');
    REQUIRE(write_endpoint(root,"y",1)==1);
    REQUIRE(drain(host,buffer)==1&&buffer[0]=='x');
    REQUIRE(gultall_ioctl(root,0,0)==0);
    for(unsigned i=2;i<16;i++)REQUIRE(drain(host,buffer)==1&&buffer[0]=='x');
    REQUIRE(drain(host,0)==-14);
    REQUIRE(drain(host,buffer)==GULTALL_CONSOLE_HOST_DRAIN_RESET&&buffer[0]=='x');
    REQUIRE(drain(host,buffer)==1&&buffer[0]=='y');
    REQUIRE(drain(host,buffer)==0&&buffer[0]=='y');
    REQUIRE(drain(host,buffer)==-11);
    REQUIRE(gultall_handle_close(host)==0&&gultall_ioctl(root,3,0)==-13);
    text("ANSI HOST CHECKS PASS\n");
    return flush()?0:1;
}

static int launch_boundary_probe(void) {
    int64_t host=gultall_console_session(GULTALL_CONSOLE_HOST_CREATE,0,gultall_console_geometry(48,11),
                                      GULTALL_CONSOLE_FEATURE_ANSI);
    REQUIRE(host>0);
    int64_t root=gultall_console_session(2,host,0,63);
    REQUIRE(root>0);
    uint8_t record[GULTALL_CONSOLE_HOST_OUTPUT_BYTES];
    REQUIRE(drain(host,record)==GULTALL_CONSOLE_HOST_DRAIN_RESET);
    gultall_seat_entry keyboard;
    gultall_seat_state state={80,1,PTR(&keyboard),1,0,0,0,0,0,0};
    REQUIRE(gultall_seat_sync(root,&state)==0);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(48,1),0)==0);

    // A virtual shell has TRANSFER and can lend input through spawn, but
    // regular attachments require DELEGATE even for an output-only mask.
    const char mode[]="writer";
    gultall_arg args[]={{PTR(path),sizeof path-1},{PTR(mode),sizeof mode-1}};
    gultall_attachment output={root,1|4|8};
    gultall_spawn_console_desc desc={
        {128,3,0,PTR(path),sizeof path-1,PTR(args),2,PTR(&output),1,0,0},
        0,0,1,0,0
    };
    REQUIRE(gultall_process_spawn(PTR(&desc))==-13);
    REQUIRE(gultall_console_session(5,root,0,0)==1);
    gultall_input_event event;
    gultall_fs_io_desc io={56,1,0,root,PTR(&event),sizeof event,0};
    REQUIRE(gultall_fs_read(PTR(&io))==sizeof event&&event.code==48&&event.value==1);

    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(46,1),0)==0);
    int64_t child=spawn(root,"wait");
    REQUIRE(child>0&&gultall_console_session(5,root,0,0)==2);
    REQUIRE(gultall_fs_read(PTR(&io))==-13);
    REQUIRE(drain(host,record)==GULTALL_CONSOLE_HOST_DRAIN_RESET);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_WAIT_OUTPUT,host,0,0)==0);
    REQUIRE(drain(host,record)>0);
    int64_t controller=gultall_console_session(6,child,0,0);
    REQUIRE(controller>0&&gultall_console_loan_isolated(controller)==1);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(30,1),0)==0);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(48,0),0)==0);
    gultall_wait_result result={0};
    REQUIRE(wait_until(child,2000000000,&result)==0);
    REQUIRE(result.kind==GULTALL_PROCESS_EXITED&&result.status==0);
    REQUIRE(gultall_console_session(5,root,0,0)==1);
    REQUIRE(gultall_fs_read(PTR(&io))==-75);
    REQUIRE(gultall_seat_sync(root,&state)==0&&(keyboard.keys[46/8]&(1u<<(46%8))));
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(46,0),0)==0);
    REQUIRE(gultall_fs_read(PTR(&io))==sizeof event&&event.code==46&&event.value==0);
    REQUIRE(gultall_handle_close(controller)==0);
    REQUIRE(gultall_handle_close(host)==0);
    text("NATIVE CONSOLE LAUNCH BOUNDARY PASS\n");
    return flush()?0:1;
}

static int partial_sync_probe(void) {
    int64_t host=gultall_console_session(GULTALL_CONSOLE_HOST_CREATE,0,gultall_console_geometry(48,11),
                                      GULTALL_CONSOLE_FEATURE_ANSI);
    REQUIRE(host>0);
    int64_t root=gultall_console_session(2,host,0,63);
    REQUIRE(root>0);
    gultall_seat_entry keyboard;
    gultall_seat_state state={80,1,PTR(&keyboard),1,0,0,0,0,0,0};
    REQUIRE(gultall_seat_sync(root,&state)==0);
    gultall_input_event events[4];
    gultall_fs_io_desc io={56,1,0,root,PTR(events),sizeof events[0],0};

    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(30,1),0)==0);
    REQUIRE(gultall_fs_read(PTR(&io))==sizeof events[0]&&events[0].code==30);
    gultall_seat_state bad=state;
    bad.entry_capacity=0;
    REQUIRE(gultall_seat_sync(root,&bad)==-34&&bad.entry_count==1);
    bad=state;
    bad.entries=0;
    REQUIRE(gultall_seat_sync(root,&bad)==-14);
    REQUIRE(gultall_fs_read(PTR(&io))==sizeof events[0]&&events[0].type==0);

    // Consume the Shift press but leave its SYN. The next two complete reports
    // release Shift and press B. At the resumed boundary only Shift is held
    // among those two keys, even though the live state has already changed.
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(42,1),0)==0);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(42,0),0)==0);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(48,1),0)==0);
    REQUIRE(gultall_fs_read(PTR(&io))==sizeof events[0]&&events[0].code==42&&events[0].value==1);
    uint64_t split=events[0].sequence;
    REQUIRE(gultall_seat_sync(root,&state)==0&&state.stream_sequence==split);
    REQUIRE(state.aggregate_modifiers==1&&keyboard.modifiers==1);
    REQUIRE((keyboard.keys[42/8]&(1u<<(42%8)))&&!(keyboard.keys[48/8]&(1u<<(48%8))));
    io.bytes=sizeof events;
    REQUIRE(gultall_fs_read(PTR(&io))==sizeof events);
    REQUIRE(events[0].code==42&&events[0].value==0&&events[0].sequence>split);
    REQUIRE(events[1].type==0&&events[1].sequence==events[0].sequence);
    REQUIRE(events[2].code==48&&events[2].value==1&&events[2].sequence>events[1].sequence);
    REQUIRE(events[3].type==0&&events[3].sequence==events[2].sequence);

    // With no later complete report, SYNC uses the live boundary and discards
    // just the partial report's SYN. The next read must start with a key.
    io.bytes=sizeof events[0];
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(48,0),0)==0);
    REQUIRE(gultall_fs_read(PTR(&io))==sizeof events[0]&&events[0].code==48&&events[0].value==0);
    split=events[0].sequence;
    REQUIRE(gultall_seat_sync(root,&state)==0&&state.stream_sequence==split);
    REQUIRE(state.aggregate_modifiers==0&&!(keyboard.keys[48/8]&(1u<<(48%8))));
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(46,1),0)==0);
    REQUIRE(gultall_fs_read(PTR(&io))==sizeof events[0]&&events[0].code==46&&events[0].value==1);
    REQUIRE(gultall_handle_close(root)==0&&gultall_handle_close(host)==0);
    text("PARTIAL REPORT SYNC PRESERVATION PASS\n");
    return flush()?0:1;
}

static int typeahead_probe(void) {
    static const char writer[]="/tests/m31a_output";
    gultall_arg args[]={{PTR(writer),sizeof writer-1},{PTR("read-one"),8}};
    int64_t host=gultall_console_session(GULTALL_CONSOLE_HOST_CREATE,0,gultall_console_geometry(48,11),
                                      GULTALL_CONSOLE_FEATURE_ANSI);
    REQUIRE(host>0);
    int64_t root=gultall_console_session(2,host,0,63);
    REQUIRE(root>0);
    uint8_t record[GULTALL_CONSOLE_HOST_OUTPUT_BYTES];
    REQUIRE(drain(host,record)==GULTALL_CONSOLE_HOST_DRAIN_RESET);
    gultall_seat_entry keyboard;
    gultall_seat_state state={80,1,PTR(&keyboard),1,0,0,0,0,0,0};
    REQUIRE(gultall_seat_sync(root,&state)==0);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(30,1),0)==0);

    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(30,0),0)==0);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(48,1),0)==0);
    gultall_spawn_console_desc launch={
        {128,3,0,PTR(writer),sizeof writer-1,PTR(args),2,0,0,0,0},
        root,63,UINT64_MAX,0,0
    };
    int64_t child=gultall_process_spawn(PTR(&launch));
    REQUIRE(child>0);
    int64_t controller=gultall_console_session(6,child,0,0);
    REQUIRE(controller>0&&gultall_console_loan_isolated(controller)==0);
    gultall_wait_result result={0};
    REQUIRE(wait_until(child,2000000000,&result)==0);
    REQUIRE(result.kind==GULTALL_PROCESS_EXITED&&result.status==0);
    REQUIRE(gultall_console_session(5,root,0,0)==1);
    gultall_input_event event;
    gultall_fs_io_desc io={56,1,0,root,PTR(&event),sizeof event,0};
    REQUIRE(gultall_fs_read(PTR(&io))==-75);
    REQUIRE(gultall_seat_sync(root,&state)==0);
    REQUIRE((keyboard.keys[30/8]&(1u<<(30%8)))&&!(keyboard.keys[48/8]&(1u<<(48%8))));
    REQUIRE(gultall_fs_read(PTR(&io))==sizeof event&&event.code==30&&event.value==0);
    REQUIRE(gultall_fs_read(PTR(&io))==sizeof event&&!event.type&&!event.code);
    REQUIRE(gultall_fs_read(PTR(&io))==sizeof event&&event.code==48&&event.value==1);
    REQUIRE(gultall_handle_close(controller)==0&&gultall_handle_close(child)==0);
    REQUIRE(drain(host,record)==GULTALL_CONSOLE_HOST_DRAIN_RESET);
    REQUIRE(drain(host,record)==-11);

    args[1]=(gultall_arg){PTR("isolate-idle"),12};
    child=gultall_process_spawn(PTR(&launch));
    REQUIRE(child>0&&drain(host,record)==GULTALL_CONSOLE_HOST_DRAIN_RESET);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_WAIT_OUTPUT,host,0,0)==0);
    REQUIRE(drain(host,record)==1&&record[0]=='i');
    controller=gultall_console_session(6,child,0,0);
    REQUIRE(controller>0&&gultall_console_loan_isolated(controller)==1);
    REQUIRE(gultall_fs_read(PTR(&io))==-13);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(48,0),0)==0);
    REQUIRE(wait_until(child,2000000000,&result)==0);
    REQUIRE(result.kind==GULTALL_PROCESS_EXITED&&result.status==0);
    REQUIRE(gultall_seat_sync(root,&state)==0&&!(keyboard.keys[48/8]&(1u<<(48%8))));
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(46,1),0)==0);
    REQUIRE(gultall_fs_read(PTR(&io))==sizeof event&&event.code==46&&event.value==1);
    REQUIRE(gultall_handle_close(controller)==0&&gultall_handle_close(child)==0);
    REQUIRE(drain(host,record)==GULTALL_CONSOLE_HOST_DRAIN_RESET);
    REQUIRE(drain(host,record)==-11);

    uint64_t loss=1;
    REQUIRE(gultall_seat_sync_with_loss(root,&state,&loss)==0&&loss==0);
    gultall_seat_info info={.size=64,.version=1};
    REQUIRE(gultall_seat_get_info(root,&info)==0&&info.capacity>0);
    for(uint64_t i=0;i<info.capacity;++i)
        REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(30,1-i%2),0)==0);
    REQUIRE(gultall_fs_read(PTR(&io))==-75);
    gultall_seat_state bad=state;
    bad.entry_capacity=0;
    REQUIRE(gultall_seat_sync_with_loss(root,&bad,&loss)==-34&&bad.entry_count==1&&loss==0);
    bad=state;
    bad.entries=0;
    REQUIRE(gultall_seat_sync_with_loss(root,&bad,&loss)==-14&&loss==0);
    REQUIRE(gultall_fs_read(PTR(&io))==-75);

    // The ordinary child can recover the queue before the lender returns.
    // Its SYNC must leave the loss marker visible to the lender's later SYNC.
    args[1]=(gultall_arg){PTR("sync-after-loss"),sizeof("sync-after-loss")-1};
    child=gultall_process_spawn(PTR(&launch));
    REQUIRE(child>0&&wait_until(child,2000000000,&result)==0);
    REQUIRE(result.kind==GULTALL_PROCESS_EXITED&&result.status==0);
    REQUIRE(gultall_seat_sync_with_loss(root,&state,&loss)==0&&loss>0);
    uint64_t prior=loss;
    REQUIRE(gultall_seat_sync_with_loss(root,&state,&loss)==0&&loss==prior);
    state.version=1;
    REQUIRE(gultall_seat_sync(root,&state)==-22);
    state.reserved=0;
    REQUIRE(gultall_seat_sync(root,&state)==0&&state.version==1&&state.reserved==0);
    REQUIRE(gultall_handle_close(child)==0);
    REQUIRE(drain(host,record)==GULTALL_CONSOLE_HOST_DRAIN_RESET&&drain(host,record)==-11);
    text("FOREGROUND LOSS GENERATION PASS\n");

    args[1]=(gultall_arg){PTR("writer"),6};
    for(unsigned i=0;i<15;i++)REQUIRE(write_endpoint(root,"x",1)==1);
    child=gultall_process_spawn(PTR(&launch));
    REQUIRE(child>0);
    // After the child fills the FIFO, the return reset can still be queued.
    REQUIRE(wait_until(child,2000000000,&result)==0);
    REQUIRE(result.kind==GULTALL_PROCESS_EXITED&&result.status==0);
    for(unsigned i=0;i<15;i++)REQUIRE(drain(host,record)==1&&record[0]=='x');
    REQUIRE(drain(host,record)==GULTALL_CONSOLE_HOST_DRAIN_RESET);
    REQUIRE(drain(host,record)==1&&record[0]=='w');
    REQUIRE(drain(host,record)==GULTALL_CONSOLE_HOST_DRAIN_RESET);
    controller=gultall_console_session(6,child,0,0);
    REQUIRE(controller>0&&gultall_handle_close(controller)==0&&gultall_handle_close(child)==0);

    for(unsigned i=0;i<16;i++)REQUIRE(write_endpoint(root,"x",1)==1);
    args[1]=(gultall_arg){PTR("cancel-writer"),sizeof("cancel-writer")-1};
    child=gultall_process_spawn(PTR(&launch));
    REQUIRE(child>0&&wait_until(child,50000000,&result)==-110);
    REQUIRE(gultall_handle_close(host)==0);
    REQUIRE(wait_until(child,2000000000,&result)==0&&result.kind==GULTALL_PROCESS_TERMINATED);
    text("SHARED TYPEAHEAD SESSION RECOVERY PASS\n");
    return flush()?0:1;
}

static int ansi_screen(uint64_t input) {
    const char begin[]="\x1b" "c\x1b[?25l\x1b[1;91;44m"
        "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW"
        "\x1b[0m\x1b[4;3H\x1b[102m\x1b[1K\x1b[49m\x1b[1;3";
    const char end[]="2m\x1b[6;1HRECOVERED\x1b]unterminated";
    gultall_seat_entry keyboard;
    gultall_seat_state state={80,1,PTR(&keyboard),1,0,0,0,0,0,0};
    REQUIRE(input&&gultall_console_isolate_input(input)==0&&gultall_seat_sync(input,&state)==0);
    REQUIRE(gultall_console_write(PTR(begin),sizeof begin-1)==sizeof begin-1);
    for(;;) {
        gultall_input_event event;
        gultall_fs_io_desc io={56,1,0,input,PTR(&event),sizeof event,0};
        REQUIRE(gultall_fs_read(PTR(&io))==(int64_t)sizeof event);
        if(event.type==1&&event.value==1) {
            REQUIRE(event.code==30);
            REQUIRE(gultall_console_write(PTR(end),sizeof end-1)==sizeof end-1);
            return 0;
        }
    }
}

static int ansi_clear(void) {
    const char before[]="\x1b" "c\x1b[31mOVERWRITTEN\x1b[1;4";
    const char after[]="4mCLEAR\x1b[0m";
    REQUIRE(gultall_console_write(PTR(before),sizeof before-1)==sizeof before-1);
    REQUIRE(gultall_console_control(0)==0);
    REQUIRE(gultall_console_write(PTR(after),sizeof after-1)==sizeof after-1);
    return 0;
}

static int wait_key(uint64_t input) {
    gultall_seat_entry keyboard;
    gultall_seat_state state={80,1,PTR(&keyboard),1,0,0,0,0,0,0};
    REQUIRE(input&&gultall_console_isolate_input(input)==0&&gultall_seat_sync(input,&state)==0&&state.entry_count==1);
    REQUIRE(geometry("WAIT ")==0);
    for(;;) {
        gultall_input_event event;
        gultall_fs_io_desc io={56,1,0,input,PTR(&event),sizeof event,0};
        REQUIRE(gultall_fs_read(PTR(&io))==(int64_t)sizeof event);
        if(event.type==1&&event.value==1) {
            REQUIRE(event.code==30);
            return geometry("GOT A ");
        }
    }
}

static int linger(void) {
    gultall_wait_result result;
    gultall_wait_desc d={64,1,1,0,0,gultall_monotonic_time()+60000000000,PTR(&result),0};
    return gultall_process_wait(PTR(&d))!=-110;
}

/* Produce a regular VFS file with distinct boundary lines. The host only
 * drives Editor and Terminal events; it never opens this guest file. */
static int editor_file(bool verify) {
    const char name[]="/m21-long.txt";
    gultall_fs_open_desc open={48,1,verify?0:GULTALL_FS_CREATE,PTR(name),sizeof name-1,
                            verify?GULTALL_FS_READ:GULTALL_FS_WRITE};
    int64_t h=gultall_fs_open(PTR(&open));
    REQUIRE(h>0);
    enum { bytes=4096, blocks=1024 };
    static char page[bytes];
    for(unsigned i=0;i<bytes;i++)page[i]=i%64==63?'\n':'A';
    page[0]='B';
    gultall_fs_io_desc io={56,1,0,h,PTR(page),bytes,0};
    if(verify) {
        REQUIRE(gultall_fs_read(PTR(&io))==bytes&&page[0]=='Z'&&page[1]=='B');
        io.offset=(blocks-1)*bytes+1;
        REQUIRE(gultall_fs_read(PTR(&io))==bytes&&page[0]=='Y'&&page[bytes-1]=='\n');
        io.offset=blocks*bytes+1;
        REQUIRE(gultall_fs_read(PTR(&io))==0);
    } else {
        for(unsigned i=0;i<blocks;i++) {
            if(i==1)page[0]='A';
            if(i+1==blocks)page[0]='Y';
            REQUIRE(gultall_fs_write(PTR(&io))==bytes);
            io.offset+=bytes;
        }
    }
    if(!verify) {
        const char scroll[]="/m21-scroll.txt";
        open.path=PTR(scroll);open.path_bytes=sizeof scroll-1;
        int64_t small=gultall_fs_open(PTR(&open));
        REQUIRE(small>0);
        for(unsigned i=0;i<40;i++) {
            char row[]="Scroll line 00\n";
            row[12]='0'+i/10;row[13]='0'+i%10;
            gultall_fs_io_desc append={56,1,0,small,PTR(row),sizeof row-1,i*(sizeof row-1)};
            REQUIRE(gultall_fs_write(PTR(&append))==sizeof row-1);
        }
        REQUIRE(gultall_handle_close(small)==0);
        const char oversized[]="/m21-too-large.txt";
        open.path=PTR(oversized);open.path_bytes=sizeof oversized-1;
        open.rights=GULTALL_FS_TRUNCATE;
        int64_t huge=gultall_fs_open(PTR(&open));
        REQUIRE(huge>0);
        gultall_fs_truncate_desc length={40,1,0,huge,2ULL<<30};
        REQUIRE(gultall_fs_truncate(PTR(&length))==0);
        REQUIRE(gultall_handle_close(huge)==0);
    }
    REQUIRE(gultall_handle_close(h)==0);
    text(verify?"EDITOR LARGE FILE OK\n":"EDITOR FIXTURE READY\n");
    return flush()?0:1;
}

static int64_t input_record(uint64_t input, gultall_input_event *event) {
    gultall_fs_io_desc read = {56,1,0,input,PTR(event),sizeof *event,0};
    return gultall_fs_read(PTR(&read));
}

static int paste_successor(uint64_t input) {
    gultall_seat_entry source;
    gultall_seat_state state = {80,1,PTR(&source),1,0,0,0,0,0,0};
    gultall_input_event event;
    REQUIRE(gultall_seat_sync(input,&state)==0);
    REQUIRE(!(source.keys[30/8] & (1u << (30%8))));
    REQUIRE(!(source.keys[48/8] & (1u << (48%8))));
    uint64_t seq = state.stream_sequence + 1;
    REQUIRE(input_record(input,&event)==sizeof event && event.sequence==seq &&
            event.type==GULTALL_EV_KEY && event.code==30 && event.value==1);
    REQUIRE(input_record(input,&event)==sizeof event && event.sequence==seq &&
            !event.type && !event.code);
    REQUIRE(input_record(input,&event)==sizeof event && event.sequence==seq+1 &&
            event.type==GULTALL_EV_PASTE && event.code==GULTALL_PASTE_CANCEL &&
            event.value==0);
    REQUIRE(input_record(input,&event)==sizeof event && event.sequence==seq+2 &&
            event.type==GULTALL_EV_KEY && event.code==48 && event.value==1);
    REQUIRE(input_record(input,&event)==sizeof event && event.sequence==seq+2 &&
            !event.type && !event.code);
    return 0;
}

static uint64_t paste_host_handle;
static uint64_t paste_transfer;
static _Atomic bool paste_writer_entered;
static _Atomic bool paste_writer_finished;

__attribute__((force_align_arg_pointer))
static void paste_writer(uint64_t unused) {
    (void)unused;
    char chunk[GULTALL_CONSOLE_HOST_PASTE_CHUNK_BYTES];
    for(unsigned i=0;i<sizeof chunk;i++)chunk[i]='x';
    __c11_atomic_store(&paste_writer_entered,true,__ATOMIC_RELEASE);
    for(uint64_t offset=0;offset<6144;offset+=sizeof chunk)
        if(gultall_console_host_paste_append(paste_host_handle,paste_transfer,
                                              offset,chunk,sizeof chunk)!=sizeof chunk)
            gultall_thread_exit(1);
    if(gultall_console_host_paste_finish(paste_host_handle,paste_transfer)!=0)
        gultall_thread_exit(2);
    __c11_atomic_store(&paste_writer_finished,true,__ATOMIC_RELEASE);
    gultall_thread_exit(0);
}

static int paste_host_probe(void) {
    int64_t host = gultall_console_session(GULTALL_CONSOLE_HOST_CREATE,0,
        gultall_console_geometry(48,11),GULTALL_CONSOLE_FEATURE_ANSI);
    REQUIRE(host>0);
    int64_t input = gultall_console_session(2,host,0,63);
    REQUIRE(input>0);
    gultall_seat_entry source;
    gultall_seat_state state = {80,1,PTR(&source),1,0,0,0,0,0,0};
    gultall_input_event event;
    REQUIRE(gultall_seat_sync(input,&state)==0);
    int64_t route = gultall_console_host_paste_route(host);
    REQUIRE(route>0);
    REQUIRE(gultall_console_host_paste_route(input)==-9);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(30,1),0)==0);
    int64_t id = gultall_console_host_paste_begin(host,route,2,false);
    REQUIRE(id>0);
    REQUIRE(gultall_console_host_paste_begin(host,route,2,false)==-16);
    REQUIRE(gultall_console_host_paste_finish(host,id)==-22);
    REQUIRE(gultall_console_host_paste_append(host,id,0,"\xce",1)==-22);
    REQUIRE(gultall_console_host_paste_append(host,id,0,"\n",1)==-22);
    REQUIRE(gultall_console_host_paste_append(host,id,1,"\xce\xa9",2)==-22);
    REQUIRE(gultall_console_host_paste_append(host,id,0,"\xce\xa9",2)==2);
    REQUIRE(gultall_console_host_paste_finish(host,id)==0);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(48,1),0)==0);
    int64_t child = spawn(input,"paste-successor");
    REQUIRE(child>0);
    gultall_wait_result result = {0};
    REQUIRE(wait_until(child,2000000000,&result)==0);
    REQUIRE(result.kind==GULTALL_PROCESS_EXITED && result.status==0);
    REQUIRE(gultall_handle_close(child)==0);
    REQUIRE(gultall_console_host_paste_begin(host,route,2,false)==-116);
    REQUIRE(gultall_console_host_paste_append(host,id,0,"x",1)==-116);
    REQUIRE(gultall_seat_sync(input,&state)==0);
    REQUIRE(source.keys[30/8] & (1u << (30%8)));
    REQUIRE(source.keys[48/8] & (1u << (48%8)));

    route = gultall_console_host_paste_route(host);
    id = gultall_console_host_paste_begin(host,route,6144,false);
    REQUIRE(id>0);
    paste_host_handle = host;
    paste_transfer = id;
    gultall_thread_desc worker = {48,1,0,PTR(paste_writer),0,8192};
    int64_t thread = gultall_thread_create(PTR(&worker));
    REQUIRE(thread>0);
    uint64_t deadline=gultall_monotonic_time()+100000000;
    while(!__c11_atomic_load(&paste_writer_entered,__ATOMIC_ACQUIRE) &&
          gultall_monotonic_time()<deadline){}
    REQUIRE(__c11_atomic_load(&paste_writer_entered,__ATOMIC_ACQUIRE));
    REQUIRE(!__c11_atomic_load(&paste_writer_finished,__ATOMIC_ACQUIRE));
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_KEY,host,gultall_console_key(30,0),0)==0);
    REQUIRE(input_record(input,0)==-14);
    REQUIRE(input_record(input,&event)==sizeof event && event.sequence==(uint64_t)id &&
            event.code==GULTALL_PASTE_BEGIN);
    for(unsigned i=0;i<6144;i++) {
        REQUIRE(input_record(input,&event)==sizeof event && event.sequence==(uint64_t)id &&
                event.type==GULTALL_EV_PASTE && event.code==GULTALL_PASTE_SCALAR && event.value=='x');
    }
    REQUIRE(input_record(input,&event)==sizeof event && event.sequence==(uint64_t)id &&
            event.type==GULTALL_EV_PASTE && event.code==GULTALL_PASTE_END);
    REQUIRE(input_record(input,&event)==sizeof event && event.sequence==(uint64_t)id+1 &&
            event.type==GULTALL_EV_KEY && event.code==30 && event.value==0);
    REQUIRE(gultall_thread_join(thread)==0);
    REQUIRE(gultall_handle_close(thread)==0);
    REQUIRE(gultall_handle_close(input)==0 && gultall_handle_close(host)==0);
    text("HOSTED PASTE CHECKS PASS\n");
    return flush()?0:1;
}

int payload_main(const gultall_startup *startup) {
    const char **argv=(void*)startup->argv;
    if(startup->argc!=2)return 2;
    const char *mode=argv[1];
    if(user_equal(mode,"editor-file"))return editor_file(false);
    if(user_equal(mode,"editor-verify"))return editor_file(true);
    if(user_equal(mode,"scrollback")) {
        for(unsigned i=0;i<60;i++) {
            text("TERMINAL ROW ");number(i);text("\n");
        }
        return flush()?0:1;
    }
    if(user_equal(mode,"geometry"))return geometry("GEOM ");
    if(user_equal(mode,"wait"))return wait_key(gultall_console_input(startup));
    if(user_equal(mode,"host"))return host_probe();
    if(user_equal(mode,"paste-host"))return paste_host_probe();
    if(user_equal(mode,"paste-successor"))return paste_successor(gultall_console_input(startup));
    if(user_equal(mode,"ansi-host"))return ansi_host_probe();
    if(user_equal(mode,"launch-boundary"))return launch_boundary_probe();
    if(user_equal(mode,"typeahead"))return typeahead_probe();
    if(user_equal(mode,"partial-sync"))return partial_sync_probe();
    if(user_equal(mode,"ansi-clear"))return ansi_clear();
    if(user_equal(mode,"ansi-screen"))return ansi_screen(gultall_console_input(startup));
    if(user_equal(mode,"writer"))return gultall_console_write(PTR("w"),1)!=1;
    if(user_equal(mode,"cancel-writer")) {
        int64_t result=gultall_console_write(PTR("w"),1);
        REQUIRE(result==-13||result==-125);
        return linger();
    }
    if(user_equal(mode,"release")) {
        REQUIRE(gultall_console_session(4,gultall_console_input(startup),0,0)==0);
        REQUIRE(gultall_console_write(PTR("r"),1)==1);
        return linger();
    }
    if(user_equal(mode,"glyphs")) {
        for(unsigned char c=32;c<=126;c++) {
            put(&c,1);
            if((c-31)%32==0||c==126)text("\n");
        }
        return flush()?0:1;
    }
    return 2;
}

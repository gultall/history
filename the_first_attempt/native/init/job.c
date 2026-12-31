/* SPDX-License-Identifier: Apache-2.0 */
/* One confined application job: the runner spawns up to two native utilities,
   owns their controllers, closes pipe aliases, waits/reaps and propagates status. */
#include "support.h"
#include "job_io.h"
static unsigned environment_count;
static char environment[16][513];
#include "utilities.h"
_Noreturn void pingu_thread_finish(void) {
    struct pingu_record result;
    basic(PINGU_THREAD_EXIT,0,0,0,&result);
    __builtin_trap();
}
static char words[16][513];
static char *arguments[16];
static struct {struct pingu_record head;unsigned char tail[1136];} launch;
#include "bound_launch.h"
#include "development_runner.h"
#include "script_broker_probe.h"
static uint64_t spawn(uint64_t image,uint64_t script,uint64_t role,char **argv,unsigned count,uint64_t in,uint64_t out,unsigned flags) {
    for(unsigned i=0;i<sizeof(launch.tail);i++)launch.tail[i]=0;
    unsigned used=0;
    launch.tail[0]=(unsigned char)count;
    for(unsigned i=0;i<count;i++) {
        unsigned length=0;while(argv[i][length])length++;
        if(used+length>512)finish(107);
        unsigned at=16+8*i;
        for(unsigned b=0;b<4;b++){launch.tail[at+b]=(unsigned char)(used>>(8*b));launch.tail[at+4+b]=(unsigned char)(length>>(8*b));}
        for(unsigned j=0;j<length;j++)launch.tail[272+used+j]=(unsigned char)argv[i][j];
        used+=length;
    }
    launch.tail[2]=(unsigned char)environment_count;
    for(unsigned i=0;i<environment_count;i++) {
        unsigned length=0;while(environment[i][length])length++;
        if(used+length>512)finish(107);
        unsigned at=16+8*(count+i);
        for(unsigned b=0;b<4;b++){launch.tail[at+b]=(unsigned char)(used>>(8*b));launch.tail[at+4+b]=(unsigned char)(length>>(8*b));}
        for(unsigned j=0;j<length;j++)launch.tail[272+used+j]=(unsigned char)environment[i][j];
        used+=length;
    }
    for(unsigned b=0;b<4;b++)launch.tail[4+b]=(unsigned char)(used>>(8*b));
    unsigned initial=(equal(argv[0],"tasktest") || equal(argv[0],"/system/bin/sharedtest"))?7:6;
    const uint64_t handles[]={in,out,error_handle,root_handle,cwd_handle,stop_handle,image};
    const uint64_t rights[]={flags&1?9:73,flags&2?11:74,74,27,27,initial==7?73:65,13};
    for(unsigned i=0;i<initial;i++)for(unsigned b=0;b<8;b++) {
        launch.tail[1024+i*16+b]=(unsigned char)(handles[i]>>(8*b));
        launch.tail[1032+i*16+b]=(unsigned char)(rights[i]>>(8*b));
    }
    launch.head=(struct pingu_record){.size=1088+initial*16,.version=1,.arg={image,script,role,flags,0,initial,0}};
    if(stop_requested())finish(125);
    if(bound_channel)return bound_spawn(in,out,flags);
    long status=pingu_call(PINGU_LAUNCH_SPAWN,&launch,launch.head.size,&output,sizeof(output));
    if(status) {
        if((status==PINGU_STATUS_STALE || status==PINGU_STATUS_CANCELED) && stop_requested())finish(125);
        finish(0x2000+(uint64_t)status);
    }
    return output.head.arg[0];
}
_Noreturn void pingu_entry(const struct pingu_start *start) {
    const struct pingu_start_extended *extended=(const void *)start;
    if(start->size!=1248 || (extended->initial_count!=6 && extended->initial_count!=7 && extended->initial_count!=8 && extended->initial_count!=11 && extended->initial_count!=12))finish(109);
    input_handle=extended->initial[0];output_handle=extended->initial[1];error_handle=extended->initial[2];
    root_handle=extended->initial[3];cwd_handle=extended->initial[4];stop_handle=extended->initial[5];
    unsigned count=extended->arguments[0]|((unsigned)extended->arguments[1]<<8);
    if(!count || count>16)finish(110);
    for(unsigned i=0;i<count;i++) {
        unsigned at=16+i*8,offset=0,length=0;
        for(unsigned b=0;b<4;b++){offset|=(unsigned)extended->arguments[at+b]<<(8*b);length|=(unsigned)extended->arguments[at+4+b]<<(8*b);}
        if(offset+length>512)finish(111);
        for(unsigned j=0;j<length;j++)words[i][j]=(char)extended->arguments[272+offset+j];
        words[i][length]=0;arguments[i]=words[i];
    }
    environment_count=extended->arguments[2]|((unsigned)extended->arguments[3]<<8);
    if(environment_count>16)finish(110);
    for(unsigned i=0;i<environment_count;i++) {
        unsigned at=16+(count+i)*8,offset=0,length=0;
        for(unsigned b=0;b<4;b++){offset|=(unsigned)extended->arguments[at+b]<<(8*b);length|=(unsigned)extended->arguments[at+4+b]<<(8*b);}
        if(length>512 || offset>512 || length>512-offset)finish(111);
        for(unsigned j=0;j<length;j++)environment[i][j]=(char)extended->arguments[272+offset+j];
        environment[i][length]=0;
    }
    if(start->role==144) {
        if(extended->initial_count!=8)finish(117);
        task_barrier(extended->initial[6],extended->initial[7]);finish(0);
    }
    if(start->role==143) {
        if(!extended->script || count<3 || (!equal(arguments[1],"--script-interpreter") && !equal(arguments[1],"--output-backlog-probe")) || !equal(arguments[2],"/launch/script"))finish(120);
        close_handle(extended->script);
        struct {struct pingu_record head;char name[15];} alias={.head={.size=78,.version=1,.arg={14}},.name="/launch/script"};
        if(pingu_call(PINGU_LAUNCH_ALIAS,&alias,78,&output,sizeof(output)))finish(121);
        uint64_t snapshot=output.head.arg[0];
        struct pingu_record info={.size=64,.version=1,.arg={snapshot}};
        if(pingu_call(PINGU_LAUNCH_INFO,&info,64,&output,sizeof(output)))finish(122);
        if(equal(arguments[1],"--output-backlog-probe")) {
            /* Fixed test-interpreter payload exercises actual PTY retirement
               without making UART input delivery part of the output oracle. */
            static unsigned char burst[2881];
            static const char alphabet[]="ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
            for(unsigned i=0;i<2880;i++)burst[i]=(unsigned char)alphabet[i%36];
            burst[2880]='\n';
            output_file=((unsigned)start->argument>>1)&1;
            for(unsigned i=0;i<20;i++)write_bytes(output_handle,burst,sizeof(burst),(int)output_file);
            close_handle(snapshot);finish(0);
        }
        if(count>=4 && equal(arguments[3],"--copy-script-broker-fixture"))script_broker_fixture_copy(extended,snapshot,count,arguments);
        if(count>=4 && equal(arguments[3],"--pingu-broker"))script_broker_probe(extended,snapshot,count,arguments);
        text("script: immutable alias bytes=");number(output.head.arg[0]);
        for(unsigned i=3;i<count;i++){text(" argument=");text(arguments[i]);}
        text("\n");close_handle(snapshot);finish(0);
    }
    if(start->role==142) {
        if(extended->initial_count!=12)finish(117);
        struct {struct pingu_record head;unsigned char data[192];} message={.head={.size=256,.version=1,.arg={extended->initial[11],8,0}}};
        struct pingu_record result;
        if(pingu_call(PINGU_SEND,&message,256,&result,64))finish(118);
        wait_io(extended->initial[11],1);
        struct pingu_record receive={.size=64,.version=1,.arg={extended->initial[11]}};
        if(pingu_call(PINGU_RECEIVE,&receive,64,&message,256)||message.head.arg[0]!=8||message.head.arg[1])finish(119);
        uint64_t instance=0;for(unsigned i=0;i<8;i++)instance|=(uint64_t)message.data[i]<<(8*i);
        text("discovery: exact instance=");number(instance);text(" protocol=pingu.probe major=1\n");finish(0);
    }
    if(start->role==141) {
        task_image=extended->initial_count==7?extended->initial[6]:0;
        input_file=(unsigned)start->argument&1;output_file=((unsigned)start->argument>>1)&1;
        utility(arguments,count);
    }
    if((start->role==160 || start->role==161) && extended->initial_count==12) {
        bound_channel=extended->initial[11];development_runner=start->role==161;
        if(development_runner)development_stdio();
    }
    else if(start->role!=140 || extended->initial_count!=11)finish(112);
    unsigned split=(unsigned)start->argument&255,input_index=((unsigned)start->argument>>8)&255,output_index=((unsigned)start->argument>>16)&255;
    unsigned redirects=(input_index!=0)+(output_index!=0);
    if(redirects>=count)finish(113);
    unsigned commands=count-redirects;
    if(development_runner && split)finish(113);
    if(split>=commands || (input_index && input_index>count) || (output_index && output_index>count))finish(113);
    uint64_t in=input_handle,out=output_handle;
    if(input_index){in=resolve(arguments[input_index-1],1);input_file=1;}
    if(output_index){out=create(arguments[output_index-1],0);output_file=1;}
    uint64_t left=0,right=0;
    if(split) {
        struct pingu_record create_pipe={.size=64,.version=1};
        struct pingu_stream_workspace pair;
        if(pingu_call(PINGU_STREAM_CREATE,&create_pipe,64,&pair,sizeof(pair)))finish(114);
        uint64_t reader=pair.head.arg[0],writer=pair.head.arg[1];
        left=spawn(extended->initial[7],start->argument&(1u<<26)?extended->initial[8]:0,start->argument&(1u<<24)?143:141,arguments,split,in,writer,input_file);
        right=spawn(extended->initial[9],start->argument&(1u<<27)?extended->initial[10]:0,start->argument&(1u<<25)?143:141,arguments+split,commands-split,reader,out,output_file<<1);
        close_handle(reader);close_handle(writer);
    } else left=spawn(extended->initial[7],start->argument&(1u<<26)?extended->initial[8]:0,start->argument&(1u<<24)?143:141,arguments,commands,in,out,input_file|(output_file<<1));
    if(development_runner)development_published(left);
    close_handle(input_handle);close_handle(output_handle);close_handle(error_handle);
    if(input_file)close_handle(in);
    if(output_file)close_handle(out);
    uint64_t status=0;
    for(unsigned i=0;i<(right?2u:1u);i++) {
        uint64_t process=i?right:left;
        wait_io(process,8);
        struct pingu_record result;
        if(basic(PINGU_INSPECT,process,1,0,&result) || !result.arg[0])finish(115);
        if(bound_channel && (result.arg[3]!=2 && result.arg[3]!=3))finish(115);
        if(bound_channel && result.arg[3]==3)finish(0x2000+result.arg[1]);
        status=result.arg[1];
    }
    finish(status);
}

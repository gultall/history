/* Real process/runtime environment assertions; hooks only inject faults and
 * observe ownership recovery. Transfer, mutations and synchronization are native. */
#include "fs_support.h"
#include "lib/environment.h"
#undef check
#define check(c) do {if(!(c)){hook(0x1ff,__LINE__);__builtin_trap();}}while(0)
static uint64_t ctl(uint64_t op,uint64_t v){return gultall_raw(0x150,op,v,0);}
static void equal(const gultall_environment *e,const char *name,const char *value) {
    gultall_arg a;check(gultall_env_get(e,name,user_strlen(name),&a)==1);
    check(a.bytes==user_strlen(value));const unsigned char *p=(void*)a.address;
    for(uint64_t i=0;i<a.bytes;i++)check(p[i]==(unsigned char)value[i]);
}
static void message(uint64_t h,uint64_t *v,bool send) {
    gultall_message_desc d={48,1,0,h,PTR(v),8};
    int64_t result=send?gultall_message_send(PTR(&d)):gultall_message_receive(PTR(&d));
    if(result!=8) {
        static const char hex[]="0123456789abcdef";
        char out[80]="ENV_IPC_FAIL r/h/send=";unsigned n=22;
        uint64_t fields[]={(uint64_t)result,h,send};
        for(unsigned f=0;f<3;f++) {
            for(int shift=60;shift>=0;shift-=4)out[n++]=hex[(fields[f]>>shift)&15];
            out[n++]=f==2?'\n':'/';
        }
        (void)gultall_console_write(PTR(out),n);
    }
    check(result==8);
}
static void complete(uint64_t h) {
    gultall_wait_result r={0};gultall_wait_desc d={64,1,0,PTR(&h),1,0,PTR(&r),0};
    check(gultall_process_wait(PTR(&d))==0&&r.kind==1&&r.status==17);check(gultall_handle_close(h)==0);
}
static int64_t launch(const gultall_environment *e,const char *program,const char *mode,const gultall_attachment *g,uint64_t count) {
    gultall_arg args[]={{PTR("environment"),11},{PTR(mode),user_strlen(mode)}};
    return gultall_env_spawn(e,program,user_strlen(program),args,2,g,count);
}
static int child(const gultall_startup *s,const char *mode) {
    ctl(5,0);
    gultall_environment e={0};check(gultall_env_from_startup(&e,s)==0);
    check((s->size==80&&s->version==3)||(s->size==96&&s->version==4));
    if(user_equal(mode,"packed")) {
        gultall_arg a;
        check(gultall_env_get(&e,"N0",2,&a)==1&&a.bytes==8193);
        check(e.count==16||e.count==64);
        gultall_env_clear(&e);
        return 17;
    }
    if(user_equal(mode,"sweep-long")){gultall_arg a;check(gultall_env_get(&e,"RAW",3,&a)==1&&a.bytes==8193);gultall_env_clear(&e);return 17;}
    if(user_equal(mode,"empty")){check(!e.count);gultall_arg a;check(gultall_env_get(&e,"A",1,&a)==0);}
    else if(user_equal(mode,"replace")){check(e.count>=1);equal(&e,"ONLY","replacement");}
    else if(user_equal(mode,"large")) {
        check(e.count==270);gultall_arg a;check(gultall_env_get(&e,"N269",4,&a)==1&&a.bytes==3);
        check(gultall_env_get(&e,"N0",2,&a)==1&&a.bytes==8193);
    } else {
        equal(&e,"A","before");equal(&e,"EMPTY","");equal(&e,"RAW","\xff==");
        if(user_equal(mode,"sweep")){gultall_env_clear(&e);return 17;}
        check(s->grant_count==2);
        const gultall_startup_grant *g=(void*)s->grants;check(g[0].type==3&&g[0].rights==2&&g[1].type==4&&g[1].rights==1);
        uint64_t value=1;message(gultall_grant(s,1),&value,true);
        check(gultall_semaphore_acquire(gultall_grant(s,0))==0);
        equal(&e,"A","before");check(gultall_env_set(&e,"A",1,mode,user_strlen(mode))==0);
        equal(&e,"A",mode);check(gultall_env_remove(&e,"EMPTY",5)==0);
        value=2;message(gultall_grant(s,1),&value,true);
    }
    gultall_env_clear(&e);return 17;
}
THREAD_ENTRY(concurrent) {
    const char *label=(void*)argument;gultall_environment e={0};
    static const unsigned char large[8193]={[0 ... 8192]='v'};
    check(gultall_env_set(&e,"LONG",4,large,sizeof large)==0);
    for(unsigned i=0;i<8;i++) {
        check(gultall_env_set(&e,"ONLY",4,"replacement",11)==0);
        gultall_attachment invalid={UINT64_MAX,1};
        check(launch(&e,"/tests/environment_probe","replace",&invalid,1)==-9);
        int64_t h=launch(&e,"/tests/environment_probe","replace",0,0);check(h>0);complete(h);
        check(gultall_env_set(&e,"THREAD",6,label,user_strlen(label))==0);equal(&e,"THREAD",label);
    }
    gultall_env_clear(&e);return 0;
}
int payload_main(const gultall_startup *s) {
    const char **argv=(void*)s->argv;
    if(s->argc==2&&user_equal(argv[0],"environment"))return child(s,argv[1]);
    gultall_environment e={0};check(gultall_env_from_startup(&e,s)==0&&!e.count);
    check(gultall_env_set(&e,"A",1,"before",6)==0);
    check(gultall_env_set(&e,"EMPTY",5,"",0)==0);
    check(gultall_env_set(&e,"RAW",3,"\xff==",3)==0);
    gultall_semaphore_desc sd={40,1,0,0,2};int64_t gate=gultall_semaphore_create(PTR(&sd));check(gate>0);
    gultall_endpoint_desc ed={40,1,0,4,8};int64_t ep=gultall_endpoint_create(PTR(&ed));check(ep>0);
    gultall_attachment grants[]={{gate,2},{ep,1}};
    int64_t one=launch(&e,"/tests/environment_probe","one",grants,2);
    int64_t two=launch(&e,"/tests/environment_probe","two",grants,2);check(one>0&&two>0);
    uint64_t value;message(ep,&value,false);check(value==1);message(ep,&value,false);check(value==1);
    check(gultall_env_set(&e,"A",1,"parent",6)==0);
    check(gultall_semaphore_release(gate)==0&&gultall_semaphore_release(gate)==0);
    message(ep,&value,false);check(value==2);message(ep,&value,false);check(value==2);
    complete(one);complete(two);equal(&e,"A","parent");
    check(gultall_handle_close(gate)==0&&gultall_handle_close(ep)==0);
    gultall_environment replacement={0},empty={0};
    check(gultall_env_set(&replacement,"ONLY",4,"replacement",11)==0);
    int64_t h=launch(&replacement,"/tests/environment_probe","replace",0,0);check(h>0);complete(h);
    h=launch(&empty,"/tests/environment_probe","empty",0,0);check(h>0);complete(h);
    h=launch(&replacement,"/tests/environment_rust","replace",0,0);check(h>0);complete(h);
    gultall_env_clear(&replacement);
    REPORT("M13B inherited/replacement/empty snapshots and synchronized isolation PASS\n");
    /* A retired descriptor is rejected from its header, even at a page boundary. */
    int64_t boundary=gultall_allocate(0,4096,3);check(boundary>0);
    uint64_t *edge=(void*)((uint64_t)boundary+4096-16);
    edge[0]=72;edge[1]=1;
    check(gultall_process_spawn(PTR(edge))==-22);
    edge[0]=88;edge[1]=2;
    check(gultall_process_spawn(PTR(edge))==-14);
    check(gultall_release(boundary,4096)==0);
    REPORT("M46D retired spawn rejected before descriptor body read PASS\n");
    gultall_arg args[]={{PTR("environment"),11},{PTR("sweep"),5}};
    check(gultall_env_set(&e,"A",1,"before",6)==0);
    gultall_arg entries[]={{PTR("A=before"),8},{PTR("EMPTY="),6},{PTR("RAW=\xff=="),7}};
    gultall_spawn_environment_desc d={88,2,0,PTR("/tests/environment_probe"),24,PTR(args),2,0,0,PTR(entries),3};
    const char *invalid[]={"A=x","=x","0A=x","A-B=x","NOEQUAL","A=x\0y"};
    for(unsigned i=1;i<6;i++) {
        entries[0]=(gultall_arg){PTR(invalid[i]),i==5?5:user_strlen(invalid[i])};check(gultall_process_spawn(PTR(&d))==-22);
    }
    entries[0]=entries[1];check(gultall_process_spawn(PTR(&d))==-22);entries[0]=(gultall_arg){PTR("A=before"),8};
    d.environment_count=UINT64_MAX;check(gultall_process_spawn(PTR(&d))==-22);d.environment_count=3;
    uint64_t saved=d.environment;d.environment=0;check(gultall_process_spawn(PTR(&d))==-14);d.environment=saved;
    entries[0].address=0;check(gultall_process_spawn(PTR(&d))==-14);entries[0].address=PTR("A=before");
    d.version=3;check(gultall_process_spawn(PTR(&d))==-22);d.version=2;
    d.size=80;check(gultall_process_spawn(PTR(&d))==-22);d.size=88;
    d.flags=1;check(gultall_process_spawn(PTR(&d))==-22);d.flags=0;
    REPORT("M13B invalid names/duplicates/NUL/overflow/mappings PASS\n");
    // Sweep every real allocation in environment-bearing spawn. Parent inputs
    // are funded before baseline; hooks require exact eventual frame/slot recovery.
    static unsigned char long_value[8193];for(unsigned i=0;i<sizeof long_value;i++)long_value[i]='v';
    user_buffer sweep_raw={0};check(user_append(&sweep_raw,"RAW=",4)&&user_append(&sweep_raw,long_value,sizeof long_value));
    entries[2]=(gultall_arg){PTR(sweep_raw.data),sweep_raw.length};args[1]=(gultall_arg){PTR("sweep-long"),10};
    ctl(2,0);ctl(3,0);uint64_t sites=0;
    for(;;sites++) {
        uint64_t before=ctl(6,0);ctl(1,sites);h=gultall_process_spawn(PTR(&d));ctl(2,0);
        if(h>0){complete(h);ctl(2,0);ctl(4,0);break;}
        check(h==-12&&ctl(6,0)==before);ctl(4,0);
    }
    check(sites>20);
    ctl(25,0);ctl(1,sites-1);check(gultall_process_spawn(PTR(&d))==-12);
    check(ctl(26,0)>0);ctl(1,0);check(gultall_process_spawn(PTR(&d))==-12);check(ctl(26,0)>0);
    ctl(27,0);ctl(2,0);ctl(4,0);
    REPORT("M13B failure under retained reaper pressure PASS\n");
    REPORT("M13B spawn allocation sweep exact recovery PASS\n");
    // Runtime mutations likewise roll back every VM allocation failure.
    user_free(&sweep_raw);
    ctl(3,0);sites=0;
    for(;;sites++) {
        ctl(1,sites);int64_t r=gultall_env_set(&e,"LONG",4,long_value,sizeof long_value);ctl(2,0);
        if(!r)break;check(r==-12);equal(&e,"A","before");ctl(4,0);
    }
    check(sites>2);gultall_env_clear(&e);REPORT("M13B runtime allocation rollback PASS\n");
    user_buffer descriptors={0},strings={0};
    for(unsigned i=0;i<270;i++) {
        char name[24]="N";unsigned n=i,at=1;char digits[10];unsigned dn=0;do{digits[dn++]='0'+n%10;n/=10;}while(n);while(dn)name[at++]=digits[--dn];name[at++]='=';
        uint64_t start=strings.length;check(user_append(&strings,name,at));
        check(user_append(&strings,i?"xyz":(const char*)long_value,i?3:sizeof long_value));
        gultall_arg a={start,strings.length-start};check(user_append(&descriptors,&a,sizeof a));
    }
    gultall_arg *many=(void*)descriptors.data;for(unsigned i=0;i<270;i++)many[i].address+=PTR(strings.data);
    d.environment=PTR(many);d.environment_count=270;args[1]=(gultall_arg){PTR("large"),5};
    for(unsigned sample=16;sample<=64;sample*=4) {
        d.environment_count=sample;
        args[1]=(gultall_arg){PTR("packed"),6};
        ctl(28,1);h=gultall_process_spawn(PTR(&d));ctl(28,0);check(h>0);complete(h);
    }
    d.environment_count=270;args[1]=(gultall_arg){PTR("large"),5};
    ctl(28,1);h=gultall_process_spawn(PTR(&d));ctl(28,0);check(h>0);complete(h);
    // Duplicate at the end exercises the whole name index across descriptor pages.
    gultall_arg last=many[269];many[269]=many[0];check(gultall_process_spawn(PTR(&d))==-22);many[269]=last;
    // An offset near a segment boundary and names spanning pages test the
    // radix cursor and merge comparisons across separate packed slices.
    static unsigned char spanning[4096+32];
    for(unsigned i=0;i<sizeof spanning;i++)spanning[i]='A';
    spanning[sizeof spanning-2]='=';spanning[sizeof spanning-1]='v';
    gultall_arg pair[]={many[0],{PTR(spanning),sizeof spanning},{PTR(spanning),sizeof spanning}};
    d.environment=PTR(pair);d.environment_count=3;
    check(gultall_process_spawn(PTR(&d))==-22);
    user_free(&descriptors);user_free(&strings);
    uint64_t threads[]={spawn(concurrent_entry,PTR("one")),spawn(concurrent_entry,PTR("two"))};
    for(unsigned i=0;i<2;i++){check(gultall_thread_join(threads[i])==0);check(gultall_handle_close(threads[i])==0);}
    REPORT("M13B multipage/population and concurrent independent environments PASS\n");
    ctl(0,0);return 0;
}

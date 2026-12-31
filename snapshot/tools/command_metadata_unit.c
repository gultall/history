/* Host adapter for the production freestanding runtime, under ASan/UBSan. */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "../payloads/lib/manual.h"
#include "../payloads/lib/manual_elf.h"
static long live,remaining=-1;
int64_t gultall_test_raw(uint64_t call,uint64_t a,uint64_t b,uint64_t c) {
    if(call==3){if(!remaining)return -12;if(remaining>0)remaining--;void *p=malloc(b);if(!p)return -12;live++;return (int64_t)(uintptr_t)p;}
    if(call==4){free((void*)(uintptr_t)a);live--;return 0;}
    if(call==0){return fwrite((void*)(uintptr_t)a,1,b,stdout);}
    if(call==52&&a==2){return fwrite((void*)(uintptr_t)b,1,c,stderr);}
    assert(0);return -1;
}
static int64_t read_at(void *context,void *out,uint64_t n,uint64_t at) {
    FILE *f=context;if(fseek(f,at,SEEK_SET))return -5;
    // Force positive short reads through the production exact-reader loop.
    if(n>17)n=17;
    size_t got=fread(out,1,n,f);return ferror(f)?-5:(int64_t)got;
}
#ifdef PARSER_TEST
const int command_failure_status=1;
extern command_result native_command_result;
extern int payload_main(const gultall_startup *);
int command_main(const gultall_startup *s) {
    assert(gultall_environment_count(s)==1);
    assert(!strcmp(gultall_environment_strings(s)[0],"PATH=/bin"));
    assert(((char**)s->argv)[s->argc]==0);
    for(uint64_t i=1;i<s->argc;i++)printf("arg=%s\n",((char**)s->argv)[i]);
    const command_interface *d=native_command_result.interface;
    printf("interface=%s\n",d->id);
    printf("ancestors=%llu\n",(unsigned long long)(native_command_result.ancestors.length/sizeof(command_scope)));
    for(uint64_t i=0;i<d->option_count;i++) {
        const command_value *v=command_get(&native_command_result,d->options[i].id);
        printf("%s=%llu:%s\n",d->options[i].id,(unsigned long long)v->count,v->value?v->value:"(none)");
    }
    return 0;
}
#endif
int main(int argc,char **argv) {
    const char *failure=getenv("FAIL_AFTER");if(failure)remaining=strtol(failure,0,10);
#ifdef PARSER_TEST
    const char *env[]={"PATH=/bin",0};
    gultall_startup_environment s={.base={.size=80,.version=3,.argc=argc,.argv=(uint64_t)argv},.environment_count=1,.envp=(uint64_t)env};
    int status=payload_main(&s.base);
#else
    assert(argc>=3);FILE *f=fopen(argv[2],"rb");assert(f);fseek(f,0,SEEK_END);long size=ftell(f);rewind(f);
    user_buffer bytes={0};int64_t status=0;
    if(!strcmp(argv[1],"elf")) {
        bool recognized=false;status=manual_elf(read_at,f,size,&bytes,&recognized);printf("elf=%lld:%u\n",(long long)status,recognized);
    }else {
        assert(user_grow(&bytes,size+1));assert(fread(bytes.data,1,size,f)==(size_t)size);bytes.length=size;
    }
    fclose(f);
    if(status>=0&&(!strcmp(argv[1],"json")||status==1)) {
        manual_document d={0};bool ok=manual_parse(&d,bytes.data,bytes.length)&&manual_validate(&d);
        printf("valid=%u exhausted=%u\n",ok,d.exhausted);
        if(ok&&argc>3)printf("selected=%llu\n",(unsigned long long)manual_select(&d,argv[3],argc>4?argv[4]:0));
        manual_clear(&d);
    }
    user_free(&bytes);
#endif
    assert(live==0);return status<0?0:0;
}

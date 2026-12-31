/* Actual C runtime under ASan/UBSan; only eager VM allocation is substituted. */
#include <assert.h>
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include <stdint.h>
static uint64_t comparisons;
#define GULTALL_ENV_COMPARE() (comparisons++)
#include "../payloads/lib/environment.h"
static long remaining=-1,live;
int64_t gultall_test_raw(uint64_t n,uint64_t a,uint64_t b,uint64_t c) {
    (void)c;
    if(n==3){if(!remaining)return -12;if(remaining>0)remaining--;void *p=malloc(b);assert(p);live++;return (intptr_t)p;}
    if(n==4){free((void*)(uintptr_t)a);live--;return 0;}
    assert(0);return -1;
}
static void equal(gultall_environment *e,const char *name,const char *value) {
    gultall_arg a;assert(gultall_env_get(e,name,strlen(name),&a)==1);
    assert(a.bytes==strlen(value)&&!memcmp((void*)a.address,value,a.bytes));
}
static void scaling_and_import(void) {
    enum { population=512 };
    static char strings[population][64];
    static gultall_arg entries[population];
    static const char *startup_strings[population+1];
    static char large[8193];
    memset(large,'v',sizeof large-1);
    memcpy(large,"BIG=",4);
    for(unsigned i=0;i<population;i++) {
        int length=snprintf(strings[i],sizeof strings[i],"COMMON_PREFIX_FOR_ENVIRONMENT_%04u=value",population-i);
        entries[i]=(gultall_arg){(uintptr_t)strings[i],(uint64_t)length};
        startup_strings[i]=strings[i];
    }
    entries[0]=(gultall_arg){(uintptr_t)large,sizeof large-1};
    startup_strings[0]=large;
    gultall_environment env={0};
    const unsigned sizes[]={16,64,256,population};
    for(unsigned sample=0;sample<sizeof sizes/sizeof sizes[0];sample++) {
        unsigned n=sizes[sample];
        unsigned bits=0;
        for(unsigned i=n;i;i>>=1)bits++;
        comparisons=0;
        assert(!gultall_env_import(&env,entries,n));
        uint64_t sort=comparisons;
        assert(sort<=2*(uint64_t)n*bits);
        gultall_arg found;
        comparisons=0;
        assert(gultall_env_get(&env,strings[n-1],strlen(strings[n-1])-6,&found)==1&&found.bytes==5);
        assert(gultall_env_get(&env,"COMMON_PREFIX_FOR_ENVIRONMENT_0000",34,&found)==0);
        printf("C environment entries=%u import-comparisons=%llu lookup-comparisons=%llu\n",
            n,(unsigned long long)sort,(unsigned long long)comparisons);
        assert(comparisons<=2*bits);
    }
    assert(gultall_env_set(&env,"KEEP",4,"old",3)==0);
    uint64_t argv[]={0};
    gultall_startup_environment startup={{80,3,0,0,(uintptr_t)argv,0,0,0},
        population,(uintptr_t)startup_strings};
    for(unsigned mode=0;mode<2;mode++) {
        for(long failure=0;;failure++) {
            long baseline=live;
            remaining=failure;
            int64_t result=mode?gultall_env_from_startup(&env,&startup.base):gultall_env_import(&env,entries,population);
            remaining=-1;
            if(!result)break;
            assert(result==-12&&live==baseline);
            equal(&env,"KEEP","old");
        }
        assert(env.count==population);
        assert(gultall_env_set(&env,"KEEP",4,"old",3)==0);
    }
    gultall_arg last=entries[population-1];
    entries[population-1]=entries[0];
    assert(gultall_env_import(&env,entries,population)==-22);
    entries[population-1]=last;
    equal(&env,"KEEP","old");
    gultall_env_clear(&env);
    assert(!live);
}

int main(void) {
    gultall_environment e={0};gultall_arg a;
    assert(gultall_env_get(&e,"A",1,&a)==0);
    assert(gultall_env_set(&e,"",0,"",0)==-22);
    assert(gultall_env_set(&e,"0bad",4,"x",1)==-22);
    assert(gultall_env_set(&e,"A",1,"x\0y",3)==-22);
    assert(gultall_env_set(&e,"A",1,"",0)==0);equal(&e,"A","");
    assert(gultall_env_set(&e,"B",1,"==",2)==0);
    assert(gultall_env_get(&e,"B",1,&a)==1);
    assert(gultall_env_set(&e,"A",1,(void*)a.address,a.bytes)==0);equal(&e,"A","==");
    assert(gultall_env_entry(&e,0,&a)&&!memcmp((void*)a.address,"A===",4));
    assert(gultall_env_remove(&e,"A",1)==0);equal(&e,"B","==");
    remaining=0;assert(gultall_env_remove(&e,"MISSING",7)==0);remaining=-1;
    gultall_arg bad[]={{(uintptr_t)"A=x",3},{(uintptr_t)"A=y",3}};
    assert(gultall_env_import(&e,bad,2)==-22);equal(&e,"B","==");
    bad[0]=(gultall_arg){(uintptr_t)"MISSING",7};assert(gultall_env_import(&e,bad,1)==-22);
    static char value[20000];memset(value,'v',sizeof value);
    for(long fail=0;;fail++) {
        long baseline=live;remaining=fail;
        int64_t r=gultall_env_set(&e,"LONG",4,value,sizeof value);remaining=-1;
        if(!r)break;
        assert(r==-12&&live==baseline);equal(&e,"B","==");assert(gultall_env_get(&e,"LONG",4,&a)==0);
    }
    // Removal/import funding failures also preserve existing bytes and order.
    long baseline=live;remaining=0;assert(gultall_env_remove(&e,"B",1)==-12);remaining=-1;
    assert(live==baseline);equal(&e,"B","==");
    gultall_arg import[]={{(uintptr_t)"NEW=value",9}};
    remaining=0;assert(gultall_env_import(&e,import,1)==-12);remaining=-1;
    assert(live==baseline);equal(&e,"B","==");
    gultall_env_clear(&e);assert(!live);
    for(unsigned i=0;i<700;i++){char name[24];int n=snprintf(name,sizeof name,"N%u",i);assert(gultall_env_set(&e,name,n,"",0)==0);}
    assert(e.count==700);gultall_env_clear(&e);assert(!live);
    uint64_t argv[]={0};gultall_startup old={64,2,0,0,(uintptr_t)argv,0,0,0};
    assert(gultall_env_from_startup(&e,&old)==-22&&!e.count);
    const char *strings[]={"A=", "B=\xff=",0};
    gultall_startup_environment startup={{80,3,0,0,(uintptr_t)argv,0,0,0},2,(uintptr_t)strings};
    assert(gultall_env_from_startup(&e,&startup.base)==0);equal(&e,"A","");equal(&e,"B","\xff=");
    startup.base.size=64;assert(gultall_env_from_startup(&e,&startup.base)==-22);equal(&e,"B","\xff=");
    gultall_env_clear(&e);assert(!live);scaling_and_import();puts("M13B C environment runtime PASS");
}

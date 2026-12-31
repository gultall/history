/* Actual shell transactions under ASan/UBSan; only native allocation/output
 * syscalls are replaced. Guest keyboard tests separately cover real spawning. */
#include <assert.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#include "../payloads/shell/shell.h"
static long fail_after=-1,live;
static unsigned handles;
static enum {
    INTERNAL, DEFAULT_FAILURE, SPAWN_FAILURE, WAIT_FAILURE, PRESERVED,
    ISOLATED, ISOLATION_FAILURE, INACTIVE_SESSION
} external_mode;

static int64_t open_handle(unsigned handle) {
    assert(!(handles&(1u<<handle)));
    handles|=1u<<handle;
    return handle;
}

int64_t gultall_test_raw(uint64_t n,uint64_t a,uint64_t b,uint64_t c) {
    (void)c;
    if(n==0)return b;
    if(n==52){assert(a==2);return c;}
    if(n==3) {
        if(fail_after==0)return -12;
        if(fail_after>0)fail_after--;
        void *p=malloc(b);if(!p)return -12;live++;return (int64_t)(uintptr_t)p;
    }
    if(n==4){free((void*)(uintptr_t)a);live--;return 0;}
    if(n==27){assert(external_mode!=INTERNAL);return open_handle(5);}
    if(n==13){assert(a>=5&&a<=7&&(handles&(1u<<a)));handles&=~(1u<<a);return 0;}
    if(n==45) {
        gultall_console_desc *d=(void*)a;
        switch(d->operation) {
        case 14:
            assert(d->handle==0);
            return external_mode==DEFAULT_FAILURE?-12:9;
        case 6:
            assert(d->handle==7&&(handles&(1u<<7)));
            return open_handle(6);
        case 31:
            assert(d->handle==6&&(handles&(1u<<6)));
            return external_mode==ISOLATION_FAILURE?-13:external_mode==ISOLATED;
        case 18:
            assert(d->handle==9&&!handles);
            return external_mode==INACTIVE_SESSION?0:1;
        default:
            assert(0);return -1;
        }
    }
    if(n==38) {
        gultall_spawn_console_desc *d=(void*)a;
        assert(d->base.size==128&&d->base.version==3&&d->base.grant_count==0);
        assert(d->foreground==9&&d->console_rights==63&&d->output_grant==UINT64_MAX);
        if(external_mode==SPAWN_FAILURE)return -12;
        return open_handle(7);
    }
    if(n==39) {
        gultall_wait_desc *d=(void*)a;
        assert(d->count==1&&*(uint64_t*)d->handles==7&&(handles&(1u<<7)));
        if(external_mode==WAIT_FAILURE)return -5;
        *(gultall_wait_result*)d->result=(gultall_wait_result){.kind=1,.status=23};
        return 0;
    }
    assert(0);return -1;
}
static void run(shell_state *s,const char *line) {
    lexed l={0};simple_command a={0};expanded_command e={0};uint64_t bad=0;
    if(shell_lex((void*)line,strlen(line),&l)&&shell_parse(&l,&a,&bad)&&shell_expand(&a,s->status,&s->variables,&e))shell_execute(s,&e);
    else s->status=1;
    user_free(&l.parts);user_free(&l.tokens);user_free(&a.words);
    user_free(&e.arguments);user_free(&e.assignments);user_free(&e.strings);
}
static void value(const gultall_environment *e,const char *name,const char *want) {
    gultall_arg v={0};int64_t r=gultall_env_get(e,name,strlen(name),&v);
    assert(r==(want?1:0));if(want)assert(!strcmp((void*)v.address,want));
}
int main(void) {
    shell_state s={0};
    run(&s,"A=first B=$A");assert(!s.status);
    value(&s.variables,"B","first");value(&s.environment,"A",0);
    run(&s,"export A");value(&s.environment,"A","first");
    run(&s,"A=second");value(&s.environment,"A","second");
    run(&s,"export EMPTY");value(&s.environment,"EMPTY","");value(&s.variables,"EMPTY","");
    run(&s,"V=' a b '");run(&s,"export X=$V");value(&s.environment,"X"," a b ");
    run(&s,"A=temp export B=new");value(&s.variables,"A","second");value(&s.environment,"B",0);
    run(&s,"A=temp unset A");value(&s.variables,"A","second");
    run(&s,"export Good=bad 1bad=x");assert(s.status==2);value(&s.variables,"Good",0);
    run(&s,"unset A 1bad");assert(s.status==2);value(&s.variables,"A","second");
    run(&s,"unset MISSING");assert(!s.status);
    run(&s,"unset A");value(&s.variables,"A",0);value(&s.environment,"A",0);
    shell_scope_clear(&s);assert(!live);
    // Every allocation failure must preserve both sets and reclaim every private
    // parsing/expansion/scope/mutation allocation. Test multipage values as well.
    char line[10000];strcpy(line,"export A=");memset(line+9,'x',sizeof line-10);line[sizeof line-1]=0;
    const char *commands[]={"A=new B=more", "export A=new B=more", "unset A B", "A=temporary export B=new",line};
    for(unsigned cmd=0;cmd<sizeof commands/sizeof *commands;cmd++) {
        bool succeeded=false;
        for(long n=0;n<256;n++) {
            fail_after=-1;s=(shell_state){0};run(&s,"export A=old B=keep");assert(!s.status);
            long baseline=live;
            fail_after=n;run(&s,commands[cmd]);fail_after=-1;
            if(s.status) {
                assert(s.status==1);value(&s.variables,"A","old");value(&s.environment,"A","old");
                value(&s.variables,"B","keep");value(&s.environment,"B","keep");assert(live==baseline);
            } else succeeded=true;
            shell_scope_clear(&s);assert(!live);
            if(succeeded)break;
        }
        assert(succeeded);
    }
    const struct { unsigned mode; shell_line_result line_result; unsigned status; } cases[]={
        {DEFAULT_FAILURE,SHELL_LINE_DONE,1},
        {SPAWN_FAILURE,SHELL_LINE_DONE,1},
        {WAIT_FAILURE,SHELL_LINE_STOP,1},
        {PRESERVED,SHELL_LINE_PRESERVE,23},
        {ISOLATED,SHELL_LINE_ISOLATED,23},
        {ISOLATION_FAILURE,SHELL_LINE_STOP,1},
        {INACTIVE_SESSION,SHELL_LINE_STOP,1},
    };
    for(unsigned i=0;i<sizeof cases/sizeof *cases;i++) {
        external_mode=cases[i].mode;
        s=(shell_state){0};
        run(&s,"/bin/worker");
        assert(!handles);
        assert(s.line_result==cases[i].line_result);
        assert(s.status==cases[i].status);
        shell_scope_clear(&s);assert(!live);
    }
    puts("Shell variables and foreground grant/wait failure cleanup PASS");
}

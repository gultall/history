#include "shell.h"
#include "../lib/command_lookup.h"
#include "../lib/power.h"

/* Frozen M31a C evaluator for the hosted behavioral-reference fixture. */
static int64_t shell_wait_external(uint64_t child,uint32_t *status,uint64_t *kind,int64_t *isolated) {
    gultall_wait_result result={0};
    gultall_wait_desc wait={64,1,0,PTR(&child),1,0,PTR(&result),0};
    int64_t r=gultall_process_wait(PTR(&wait));
    if(r==0) {
        *kind=result.kind;
        *status=result.kind==GULTALL_PROCESS_EXITED?(uint32_t)result.status:
            result.kind==GULTALL_PROCESS_OUT_OF_MEMORY?137:
            result.kind==GULTALL_PROCESS_FAULTED?139:143;
    }
    int64_t controller=gultall_console_session(6,child,0,0);
    *isolated=controller>0?gultall_console_loan_isolated(controller):controller;
    if(controller>0)gultall_handle_close(controller);
    gultall_handle_close(child);
    return r;
}
static int64_t shell_spawn_external(const gultall_environment *environment,const user_buffer *path,
                                    const expanded_command *command) {
    const gultall_arg *args=(const void*)command->arguments.data;
    return gultall_env_spawn_mode(true,environment,
        path->data,path->length-1,args,argument_count(command),0,0);
}

static void execute_command(shell_state *state,const expanded_command *c) {
    const char *name=argument(c,0);
    if(user_equal(name,"cd")) {state->status=builtin_cd(state,c);return;}
    if(user_equal(name,"help")) {state->status=builtin_help(state,c);return;}
    if(user_equal(name,"exit")) {state->status=builtin_exit(state,c);return;}
    if(user_equal(name,"export")) {state->status=builtin_export(state,c);return;}
    if(user_equal(name,"unset")) {state->status=builtin_unset(state,c);return;}
    if(user_equal(name,"remount-root")) {
        if(argument_count(c)!=1) {
            state->status=usage(name);
        } else {
            int64_t result=user_power_request(state->power_endpoint,GULTALL_POWER_REMOUNT_ROOT);
            state->status=result<0?error(name,"remount failed",result):0;
            if(result==0) text("System root is writable until reboot.\n");
        }
        return;
    }
    if(user_equal(name,"shutdown") || user_equal(name,"reboot")) {
        if (argument_count(c)!=1) {
            state->status=usage(name);
        } else {
            uint64_t action=user_equal(name,"shutdown")?GULTALL_POWER_SHUTDOWN:GULTALL_POWER_REBOOT;
            state->status=error(name,"power transition failed",user_power_request(state->power_endpoint,action));
        }
        return;
    }
    if(!*name) {state->status=127;error("shell","empty command",-2);return;}
    gultall_arg value={0};
    int present=gultall_env_get(&state->variables,"PATH",4,&value);
    command_lookup lookup=command_lookup_begin(name,(const char*)value.address,value.bytes,present==1);
    user_buffer path={0};
    int64_t handle=-2,last=-2;
    bool unexecutable=false;
    for(;;) {
        int candidate=command_lookup_next(&lookup,&path);
        if(candidate<0)goto oom;
        if(!candidate)goto missing;
        // This probe classifies lookup failures only. Spawn takes the definitive
        // immutable VFS snapshot; a namespace race can still remove the candidate.
        int64_t located=open_path((char*)path.data,0,8);
        last=located;
        if(located>=0) {
            gultall_handle_close(located);
            last=shell_spawn_external(&state->environment,&path,c);
            if(last>=0){handle=last;break;}
        }
        if(last==-12)goto oom;
        if(last!=-2&&last!=-20)unexecutable=true;
    }
    uint32_t status=0;
    uint64_t kind=0;
    int64_t isolated=0;
    int64_t r=shell_wait_external(handle,&status,&kind,&isolated);
    int64_t console=gultall_console_default();
    if(r<0 || (isolated!=0 && isolated!=1) || console<0 ||
       gultall_console_session(18,console,0,0)!=1 || !text("\n") || !flush()) {
        state->line_result=SHELL_LINE_STOP;
        state->status=1;
        goto done;
    }
    state->line_result=isolated?SHELL_LINE_ISOLATED:SHELL_LINE_PRESERVE;
    state->status=status;
    if(kind!=GULTALL_PROCESS_EXITED)error("shell","abnormal child termination",kind);
    goto done;
    missing:state->status=unexecutable?126:127;error("shell",name,last);goto done;
    oom:state->status=error("shell","allocation",-12);
    done:user_free(&path);
}

void shell_execute(shell_state *state,const expanded_command *c) {
    uint64_t count=argument_count(c),assignments=c->assignments.length/sizeof(gultall_arg);
    if(!count&&!assignments)return;
    shell_state scope={0};
    if(!shell_scope_copy(&scope,state)) {state->status=error("shell","scope allocation",-12);return;}
    scope.power_endpoint=state->power_endpoint;
    const gultall_arg *entries=(void*)c->assignments.data;
    int r=0;
    for(uint64_t i=0;i<assignments;i++) {
        r=shell_assign(&scope,(void*)entries[i].address,count!=0);
        if(r)break;
    }
    if(r) {state->status=r;error("shell","assignment",r==1?-12:-22);}
    else {
        if(count)execute_command(&scope,c);else scope.status=0;
        state->line_result=scope.line_result;
        state->status=scope.status;state->exiting=scope.exiting;state->exit_status=scope.exit_status;
        bool mutation=!count||user_equal(argument(c,0),"export")||user_equal(argument(c,0),"unset");
        if(mutation&&(!count||!assignments)&&scope.status==0) {
            shell_scope_clear(state);
            state->variables=scope.variables;state->environment=scope.environment;
            scope.variables=(gultall_environment){0};scope.environment=(gultall_environment){0};
        }
    }
    shell_scope_clear(&scope);
}

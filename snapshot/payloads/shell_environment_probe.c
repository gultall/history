/* Shell integration caller: its own mutation and subsequent real child spawn
 * must not modify the calling shell's exported snapshot. */
#include "commands/common.h"
#include "lib/environment.h"
static int child(const gultall_environment *env,unsigned expected) {
    gultall_arg args[]={{PTR("printenv"),8},{PTR("SHELL_TEST"),10}};
    int64_t h=gultall_env_spawn(env,"/bin/printenv",13,args,2,0,0);
    if(h<0)return error("shell environment probe","spawn",h);
    gultall_wait_result result={0};gultall_wait_desc wait={64,1,0,PTR(&h),1,0,PTR(&result),0};
    int64_t r=gultall_process_wait(PTR(&wait));gultall_handle_close(h);
    return r==0&&result.kind==1&&result.status==expected?0:1;
}
int payload_main(const gultall_startup *s) {
    gultall_environment env={0},empty={0};gultall_arg value={0};int result=1;
    if(gultall_env_from_startup(&env,s)<0)goto done;
    if(gultall_env_get(&env,"SHELL_TEST",10,&value)!=1||!user_equal((void*)value.address,"parent"))goto done;
    if(gultall_env_set(&env,"SHELL_TEST",10,"child",5)<0)goto done;
    if(child(&env,0)||child(&empty,1))goto done;
    if(gultall_env_remove(&env,"SHELL_TEST",10)<0||gultall_env_get(&env,"SHELL_TEST",10,&value)!=0)goto done;
    text("M13C child mutation and explicit empty snapshot PASS\n");result=0;
    done:gultall_env_clear(&env);return finish(result);
}

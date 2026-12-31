/* Generated native entry owns parser results and normalized argv until command
 * completion. Construction failure has no command side effects. Diagnostics use
 * the allocation-free writer, and all private allocations unwind on every exit. */
#include "../user_log.h"
extern const int command_failure_status;
static int command_run(const command_interface *definition,const gultall_startup *s,int (*run)(const gultall_startup *)) {
    command_result *r=&native_command_result;
    int result=command_parse(definition,s->argc,(const char *const*)s->argv,r);
    user_buffer argv={0};
    if(!result) {
        const char *name=s->argc?((const char *const*)s->argv)[0]:definition->id;
        if(!user_append(&argv,&name,sizeof name)||!user_append(&argv,r->operands.data,r->operands.length)||!user_append(&argv,&(const char*){0},sizeof(char*)))result=1;
        else {
            gultall_startup_console normalized={.base={.base=*s,.environment_count=gultall_environment_count(s),
                .envp=(uint64_t)gultall_environment_strings(s)}};
            if(s->version==4){normalized.console_output=((const gultall_startup_console*)s)->console_output;normalized.console_input=gultall_console_input(s);}
            normalized.base.base.argc=argv.length/sizeof(char*)-1;normalized.base.base.argv=(uint64_t)argv.data;
            result=run(&normalized.base.base);
            goto done;
        }
    }
    user_log log;
    log.used=0;
    log.diagnostic=true;
    const char *message=result==1?"allocation failed":r->error;
    bool ok=(result!=2||user_log_write(&log,"usage: ",7))&&user_log_write(&log,definition->id,user_strlen(definition->id))&&user_log_write(&log,": ",2)&&user_log_write(&log,message,user_strlen(message));
    const char *details[]={r->option,r->related};
    for(unsigned i=0;i<2&&ok;i++)if(details[i]) {
        ok=user_log_write(&log," ",1);
        const char *detail=details[i];
        for(uint64_t j=0;j<r->interface->option_count;j++) {
            const command_option *o=&r->interface->options[j];
            if(user_equal(detail,o->id)) {
                const char *prefix=o->long_name?"--":"-";
                ok=ok&&user_log_write(&log,prefix,user_strlen(prefix));
                detail=o->long_name?o->long_name:o->short_name;break;
            }
        }
        // Definitions are trusted build inputs; argv diagnostics are sanitized.
        for(const unsigned char *p=(const void*)detail;*p&&ok;p++) {
            unsigned char c=*p;
            if(c<32||c>=127)c='?';
            ok=user_log_write(&log,&c,1);
        }
    }
    if(!ok||!user_log_write(&log,"\n",1)||!user_log_flush(&log))result=1;
    if(result==1)result=command_failure_status;
    done:user_free(&argv);command_clear(r);return result;
}

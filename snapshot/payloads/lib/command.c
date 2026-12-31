#include "command.h"
bool command_u64(const char *s,uint64_t *out) {
    uint64_t n=0;if(!*s)return false;
    for(;*s;s++){if(*s<'0'||*s>'9'||n>(UINT64_MAX-(*s-'0'))/10)return false;n=n*10+(*s-'0');}
    *out=n;return true;
}
void command_clear(command_result *r) {
    for(uint64_t i=0;i<r->ancestors.length/sizeof(command_scope);i++) {
        command_scope *scope=&((command_scope*)r->ancestors.data)[i];user_free(&scope->operands);user_free(&scope->values);
    }
    user_free(&r->ancestors);user_free(&r->operands);user_free(&r->values);*r=(command_result){0};
}
const command_value *command_scope_get(const command_scope *r,const char *id) {
    for(uint64_t i=0;i<r->interface->option_count;i++)if(user_equal(r->interface->options[i].id,id))return &((command_value*)r->values.data)[i];
    return 0;
}
const command_value *command_get(const command_result *r,const char *id) {
    command_scope scope={r->interface,r->operands,r->values};return command_scope_get(&scope,id);
}
static int invalid(command_result *r,const char *message,const char *option,const char *related) {
    r->error=message;r->option=option;r->related=related;return 2;
}
static bool equal_n(const char *a,const char *b,uint64_t n) {
    for(uint64_t i=0;i<n;i++)if(!a[i]||a[i]!=b[i])return false;
    return !a[n];
}
static int validate_result(const command_interface *c,command_result *r) {
    uint64_t used=0,count=r->operands.length/sizeof(char*);
    for(uint64_t j=0;j<c->argument_count;j++) {
        const command_argument *a=&c->arguments[j];uint64_t n=count-used;
        if(!a->unbounded&&n>a->max)n=a->max;
        if(n<a->min)return invalid(r,"missing argument",a->metavar,0);
        for(uint64_t x=0;x<n;x++){uint64_t value;if(a->numeric&&!command_u64(((const char**)r->operands.data)[used+x],&value))return invalid(r,"expected decimal u64",a->metavar,0);}
        used+=n;
        if(!n&&a->value){const char *value=a->value;if(!user_append(&r->operands,&value,sizeof value))return 1;count++;used++;}
    }
    if(used!=count)return invalid(r,"too many arguments",0,0);
    for(uint64_t j=0;j<c->constraint_count;j++) {
        const command_constraint *k=&c->constraints[j];const char *first=0,*second=0;uint64_t present=0;
        for(uint64_t x=0;x<k->count;x++)if(command_get(r,k->ids[x])->count){present++;if(!first)first=k->ids[x];else if(!second)second=k->ids[x];}
        if(!k->option&&present>1)return invalid(r,"conflicting explicit options",first,second);
        if(k->option&&command_get(r,k->option)->count&&present!=k->count) {
            for(uint64_t x=0;x<k->count;x++)if(!command_get(r,k->ids[x])->count)return invalid(r,"option requires explicit option",k->option,k->ids[x]);
        }
    }
    return 0;
}
int command_parse(const command_interface *c,uint64_t argc,const char *const *argv,command_result *r) {
    r->interface=c;
    for(uint64_t j=0;j<c->option_count;j++) {
        command_value value={0,c->options[j].value};
        if(!user_append(&r->values,&value,sizeof value))return 1;
    }
    bool scan=c->mode!=2;
    for(uint64_t i=1;i<argc;i++) {
        const char *s=argv[i];bool consumed=false;
        if(scan&&c->terminator&&user_equal(s,"--")){scan=false;continue;}
        bool known=true;
        if(scan&&c->unknown_operand&&s[0]=='-'&&s[1]&&s[1]!='-') {
            for(uint64_t p=1;s[p];p++) {
                const command_option *match=0;
                for(uint64_t j=0;j<c->option_count;j++)if(c->options[j].short_name&&c->options[j].short_name[0]==s[p]&&(c->clusters||!s[p+1]))match=&c->options[j];
                if(!match){known=false;break;}
                if(!match->flag||!c->clusters)break;
            }
        }
        if(scan&&known&&s[0]=='-'&&s[1]&&!user_equal(s,"--")) {
            uint64_t name=1;
            bool long_name=s[1]=='-';
            if(long_name){name=2;while(s[name]&&s[name]!='=')name++;}
            uint64_t pos=1;
            do {
                uint64_t found=c->option_count;
                for(uint64_t j=0;j<c->option_count;j++) {
                    const command_option *o=&c->options[j];
                    if(long_name?(o->long_name&&equal_n(o->long_name,s+2,name-2)):
                        (o->short_name&&o->short_name[0]==s[pos]&&(c->clusters||!s[pos+1]))) {found=j;break;}
                }
                if(found==c->option_count) {
                    if(c->unknown_operand&&!consumed)break;
                    return invalid(r,"unknown option",s,0);
                }
                const command_option *o=&c->options[found];
                command_value *v=&((command_value*)r->values.data)[found];
                if(v->count&&!o->repeatable)return invalid(r,"repeated option",s,0);
                const char *value="true";
                if(o->flag) {
                    if(long_name&&s[name])return invalid(r,"flag takes no value",s,0);
                } else {
                    if(long_name&&s[name]=='=')value=s+name+1;
                    else if(!long_name&&c->clusters&&s[pos+1])value=s+pos+1;
                    else {if(++i==argc)return invalid(r,"missing option value",s,0);value=argv[i];}
                    uint64_t n;if(o->numeric&&!command_u64(value,&n))return invalid(r,"expected decimal u64",s,0);
                }
                if(v->count==UINT64_MAX)return invalid(r,"option count overflow",s,0);
                v->count++;v->value=value;consumed=true;
                if(long_name||!c->clusters||!o->flag)break;
                pos++;
            }while(s[pos]);
            if(consumed)continue;
        }
        if(c->child_count) {
            uint64_t minimum=0;
            for(uint64_t j=0;j<c->argument_count;j++) {
                if(c->arguments[j].min>UINT64_MAX-minimum)return invalid(r,"argument cardinality overflow",0,0);
                minimum+=c->arguments[j].min;
            }
            if(r->operands.length/sizeof(char*)>=minimum) {
                const command_interface *child=0;
                for(uint64_t j=0;j<c->child_count;j++)if(user_equal(c->children[j]->id,s))child=c->children[j];
                if(child) {
                    int status=validate_result(c,r);if(status)return status;
                    if(r->ancestors.length/sizeof(command_scope)>=15)return invalid(r,"command hierarchy exceeds 16",0,0);
                    command_scope parent={c,r->operands,r->values};
                    if(!user_append(&r->ancestors,&parent,sizeof parent))return 1;
                    r->operands=(user_buffer){0};r->values=(user_buffer){0};
                    return command_parse(child,argc-i,argv+i,r);
                }
                if(!c->argument_count)return invalid(r,"unknown subcommand",s,0);
            }
        }
        if(c->mode==0)scan=false;
        if(!user_append(&r->operands,&s,sizeof s))return 1;
    }
    return validate_result(c,r);
}

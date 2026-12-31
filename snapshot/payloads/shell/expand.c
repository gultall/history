#include "shell.h"
static bool field(expanded_command *out,user_buffer *list,uint64_t start) {
    gultall_arg a={start,out->strings.length-start};
    return user_append(&out->strings,"",1)&&user_append(list,&a,sizeof a);
}
/* Only unquoted expansion bytes split, on fixed ASCII space/tab/newline.
 * Literal/escaped bytes never split; quote markers preserve explicit empties.
 * Offsets remain valid across growth and become pointers only at the end. */
bool shell_expand(const simple_command *ast,unsigned status,const gultall_environment *variables,expanded_command *out) {
    const shell_token *words=(void*)ast->words.data;
    const word_part *parts=(void*)ast->lex->parts.data;
    gultall_environment assigned={0};
    if(ast->words.length&&words[0].assignment_parts) {
        if(gultall_env_clone(&assigned,variables))goto fail;
    }
    for(uint64_t i=0;i<ast->words.length/sizeof *words;i++) {
        bool assignment=words[i].assignment_parts!=0,active=false;
        uint64_t start=out->strings.length;
        for(uint64_t j=0;j<words[i].count;j++) {
            const word_part *p=&parts[words[i].first+j];
            char digits[10];
            const unsigned char *bytes=&p->byte;
            uint64_t length=p->kind==PART_LITERAL?1:0;
            if(j==0&&!assignment&&p->kind==PART_LITERAL&&p->quote==QUOTE_NONE&&
               !p->escaped&&p->byte=='~'&&(p->span.end==words[i].span.end||
                   ast->lex->source[p->span.end]=='/')) {
                gultall_arg home={0};
                int found=gultall_env_get(variables,"HOME",4,&home);
                if(found<0)goto fail;
                if(found){bytes=(void*)home.address;length=home.bytes;}
            } else if(p->kind==PART_STATUS) {
                unsigned at=10,n=status;
                do {digits[--at]='0'+n%10;n/=10;}while(n);
                bytes=(void*)(digits+at);length=10-at;
            } else if(p->kind==PART_PARAMETER) {
                gultall_arg value={0};
                if(gultall_env_get(assignment?&assigned:variables,ast->lex->source+p->name_at,p->name_bytes,&value)<0)goto fail;
                bytes=(void*)value.address;length=value.bytes;
            }
            bool split=!assignment&&!words[i].assignment_value&&p->quote==QUOTE_NONE&&(p->kind==PART_PARAMETER||p->kind==PART_STATUS);
            if(!split)active=true;
            for(uint64_t k=0;k<length;k++) {
                if(split&&(bytes[k]==' '||bytes[k]=='\t'||bytes[k]=='\n')) {
                    if(active&&!field(out,&out->arguments,start))goto fail;
                    active=false;start=out->strings.length;
                } else {
                    if(!active)start=out->strings.length;
                    active=true;
                    if(!user_append(&out->strings,bytes+k,1))goto fail;
                }
            }
        }
        if(active&&!field(out,assignment?&out->assignments:&out->arguments,start))goto fail;
        if(assignment) {
            uint64_t name=words[i].assignment_parts-1;
            const unsigned char *entry=out->strings.data+start;
            if(gultall_env_set(&assigned,entry,name,entry+name+1,out->strings.length-start-name-2)<0)goto fail;
        }
    }
    user_buffer *lists[]={&out->arguments,&out->assignments};
    for(unsigned j=0;j<2;j++) {
        gultall_arg *args=(void*)lists[j]->data;
        for(uint64_t i=0;i<lists[j]->length/sizeof *args;i++)args[i].address+=PTR(out->strings.data);
    }
    gultall_env_clear(&assigned);return true;
fail:gultall_env_clear(&assigned);return false;
}

#include "shell.h"
/* grammar: simple-command := {assignment-word} [WORD {WORD}].
 * Classify source syntax before expansion. Reserved operators are rejected
 * before execution, and quote/escape/parameter spans remain in the AST. */
bool shell_parse(const lexed *lex,simple_command *out,uint64_t *bad) {
    out->lex=lex;
    const shell_token *t=(void*)lex->tokens.data;
    uint64_t count=lex->tokens.length/sizeof *t;
    bool leading=true,declaration=false;
    const word_part *parts=(void*)lex->parts.data;
    for(uint64_t i=0;i<count;i++) {
        if(t[i].kind!=TOKEN_WORD) {
            *bad=t[i].span.begin;
            return false;
        }
        shell_token word=t[i];
        if(leading) {
            for(uint64_t j=0;j<word.count;j++) {
                const word_part *p=&parts[word.first+j];
                if(p->kind!=PART_LITERAL||p->quote!=QUOTE_NONE||p->escaped)break;
                if(p->byte=='=') {
                    if(!gultall_env_name(lex->source+word.span.begin,j)) {
                        *bad=word.span.begin;return false;
                    }
                    word.assignment_parts=j+1;break;
                }
            }
            if(!word.assignment_parts) {
                leading=false;
                const char *name="export";
                declaration=word.count==6;
                for(uint64_t j=0;declaration&&j<6;j++) {
                    const word_part *p=&parts[word.first+j];
                    declaration=p->kind==PART_LITERAL&&p->quote==QUOTE_NONE&&!p->escaped&&p->byte==name[j];
                }
            }
        }
        else if(declaration) {
            for(uint64_t j=0;j<word.count;j++) {
                const word_part *p=&parts[word.first+j];
                if(p->kind!=PART_LITERAL||p->quote!=QUOTE_NONE||p->escaped)break;
                if(p->byte=='=') {word.assignment_value=gultall_env_name(lex->source+word.span.begin,j);break;}
            }
        }
        if(!user_append(&out->words,&word,sizeof word)) {
            *bad=UINT64_MAX;
            return false;
        }
    }
    if(count)out->span=(source_span) {
        t[0].span.begin,t[count-1].span.end
    };
    return true;
}

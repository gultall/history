#include "shell.h"
static bool fail(lexed *out,uint64_t at,const char *message) {
    out->error_at=at;
    out->error=message;
    return false;
}
static bool part(lexed *out,uint64_t a,uint64_t b,part_kind kind,quote_kind quote,bool escaped,unsigned char byte) {
    word_part p= {
        {
            a,b
        },kind,quote,escaped,byte,0,0
    };
    if(!user_append(&out->parts,&p,sizeof p)) {
        out->exhausted=true;
        return fail(out,a,"allocation failed");
    }
    return true;
}
static bool token(lexed *out,shell_token t) {
    if(!user_append(&out->tokens,&t,sizeof t)) {
        out->exhausted=true;
        return fail(out,t.span.begin,"allocation failed");
    }
    return true;
}
static bool space(unsigned char c) {
    return c==' '||c=='\t';
}
static bool operator(unsigned char c) {
    return c=='|'||c=='&'||c==';'||c=='<'||c=='>'||c=='('||c==')';
}
bool shell_lex(const unsigned char *s,uint64_t n,lexed *out) {
    out->source=s;
    uint64_t i=0;
    while(i<n) {
        if(space(s[i])) {
            i++;
            continue;
        }
        shell_token t= {
            {
                i,i
            },TOKEN_WORD,out->parts.length/sizeof(word_part),0,false,0
        };
        if(operator(s[i])) {
            t.kind=TOKEN_OPERATOR;
            t.span.end=++i;
            if(!token(out,t))return false;
            continue;
        }
        quote_kind q=QUOTE_NONE;
        uint64_t quote_at=0;
        while(i<n) {
            unsigned char ch=s[i];
            if(q==QUOTE_NONE&&(space(ch)||operator(ch)))break;
            uint64_t start=i++;
            if(!ch||ch=='\n'||ch=='\r')return fail(out,start,"invalid line byte");
            if(q!=QUOTE_SINGLE&&ch=='\\') {
                if(i==n)return fail(out,start,"unfinished escape");
                // In double quotes, only dollar, backtick, quote and backslash escape.
                unsigned char next=s[i];
                if(!next||next=='\n'||next=='\r')return fail(out,i,"invalid line byte");
                if(q==QUOTE_DOUBLE&&next!='$'&&next!='`'&&next!='"'&&next!='\\') {
                    if(!part(out,start,i,PART_LITERAL,q,false,ch))return false;
                    continue;
                }
                if(!part(out,start,++i,PART_LITERAL,q,true,next))return false;
                continue;
            }
            if(ch=='\''&&q!=QUOTE_DOUBLE) {
                if(q==QUOTE_SINGLE)q=QUOTE_NONE;
                else {
                    q=QUOTE_SINGLE;
                    quote_at=start;
                }
                if(!part(out,start,i,PART_EMPTY,QUOTE_SINGLE,false,0))return false;
                continue;
            }
            if(ch=='"'&&q!=QUOTE_SINGLE) {
                if(q==QUOTE_DOUBLE)q=QUOTE_NONE;
                else {
                    q=QUOTE_DOUBLE;
                    quote_at=start;
                }
                if(!part(out,start,i,PART_EMPTY,QUOTE_DOUBLE,false,0))return false;
                continue;
            }
            if(q!=QUOTE_SINGLE&&ch=='$') {
                if(i<n&&s[i]=='?') {
                    if(!part(out,start,++i,PART_STATUS,q,false,0))return false;
                    continue;
                }
                bool braced=i<n&&s[i]=='{';
                if(braced)i++;
                uint64_t name=i;
                while(i<n&&((s[i]>='A'&&s[i]<='Z')||(s[i]>='a'&&s[i]<='z')||s[i]=='_'||(i>name&&s[i]>='0'&&s[i]<='9')))i++;
                uint64_t bytes=i-name;
                if(!bytes||(braced&&(i==n||s[i]!='}')))return fail(out,start,"unsupported parameter expansion");
                if(braced)i++;
                if(!part(out,start,i,PART_PARAMETER,q,false,0))return false;
                word_part *p=(void*)out->parts.data;
                p[out->parts.length/sizeof *p-1].name_at=name;
                p[out->parts.length/sizeof *p-1].name_bytes=bytes;
                continue;
            }
            if(q!=QUOTE_SINGLE&&ch=='`')return fail(out,start,"command substitution is unsupported");
            if(!part(out,start,i,PART_LITERAL,q,false,ch))return false;
        }
        if(q!=QUOTE_NONE)return fail(out,quote_at,"unclosed quote");
        t.span.end=i;
        t.count=out->parts.length/sizeof(word_part)-t.first;
        if(!token(out,t))return false;
    }
    return true;
}

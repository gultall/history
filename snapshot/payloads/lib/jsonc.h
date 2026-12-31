/* In-place, nonrecursive JSONC tokenizer for native configuration schemas. */
#ifndef GULTALL_JSONC_H
#define GULTALL_JSONC_H
#include <stdbool.h>
#include <stdint.h>
enum { J_END=256,J_STRING,J_NUMBER,J_TRUE,J_FALSE,J_ERROR };
typedef struct {
    unsigned char *at,*end;
    int token;
    char *text;
    uint64_t number;
} json_parser;
static inline unsigned hex_digit(unsigned c) {
    if(c>='0' && c<='9')return c-'0';
    if(c>='a' && c<='f')return c-'a'+10;
    if(c>='A' && c<='F')return c-'A'+10;
    return 16;
}
static inline bool json_hex(json_parser *p,uint32_t *value) {
    if(p->end-p->at<4)return false;
    *value=0;
    for(unsigned i=0;i<4;i++){unsigned h=hex_digit(*p->at++);if(h==16)return false;*value=*value*16+h;}
    return true;
}
static inline bool json_scalar(json_parser *p,uint32_t *value) {
    unsigned first=*p->at++;
    if(first<0x80){*value=first;return first>=32;}
    unsigned count;uint32_t min,v;
    if(first>=0xc2 && first<=0xdf){count=1;min=0x80;v=first&31;}
    else if(first>=0xe0 && first<=0xef){count=2;min=0x800;v=first&15;}
    else if(first>=0xf0 && first<=0xf4){count=3;min=0x10000;v=first&7;}
    else return false;
    if((uint64_t)(p->end-p->at)<count)return false;
    while(count--){unsigned c=*p->at++;if((c&0xc0)!=0x80)return false;v=(v<<6)|(c&63);}
    if(v<min || v>0x10ffff || (v>=0xd800 && v<=0xdfff))return false;
    *value=v;return true;
}
static inline unsigned char *json_encode(unsigned char *out,uint32_t v) {
    if(v<0x80)*out++=v;
    else if(v<0x800){*out++=0xc0|(v>>6);*out++=0x80|(v&63);}
    else if(v<0x10000){*out++=0xe0|(v>>12);*out++=0x80|((v>>6)&63);*out++=0x80|(v&63);}
    else{*out++=0xf0|(v>>18);*out++=0x80|((v>>12)&63);*out++=0x80|((v>>6)&63);*out++=0x80|(v&63);}
    return out;
}
static inline void json_next(json_parser *p) {
    for(;;){
        while(p->at<p->end && (*p->at==' ' || *p->at=='\t' || *p->at=='\r' || *p->at=='\n'))p->at++;
        if(p->at==p->end){p->token=J_END;return;}
        if(*p->at!='/')break;
        if(p->end-p->at<2){p->token=J_ERROR;return;}
        if(p->at[1]=='/') {p->at+=2;while(p->at<p->end && *p->at!='\n')p->at++;}
        else if(p->at[1]=='*'){
            p->at+=2;while(p->end-p->at>=2 && !(p->at[0]=='*' && p->at[1]=='/'))p->at++;
            if(p->end-p->at<2){p->token=J_ERROR;return;}p->at+=2;
        }else{p->token=J_ERROR;return;}
    }
    unsigned c=*p->at++;
    if(c=='"'){
        unsigned char *out=p->at;p->text=(char*)out;
        while(p->at<p->end){
            if(*p->at=='"'){p->at++;*out=0;p->token=J_STRING;return;}
            uint32_t v;
            if(*p->at=='\\'){
                p->at++;if(p->at==p->end)break;
                unsigned e=*p->at++;
                if(e=='u'){
                    if(!json_hex(p,&v))break;
                    if(v>=0xd800 && v<=0xdbff){
                        if(p->end-p->at<2 || p->at[0]!='\\' || p->at[1]!='u')break;
                        p->at+=2;uint32_t low;if(!json_hex(p,&low) || low<0xdc00 || low>0xdfff)break;
                        v=0x10000+((v-0xd800)<<10)+(low-0xdc00);
                    }else if(v>=0xdc00 && v<=0xdfff)break;
                }else if(e=='"' || e=='\\' || e=='/')v=e;
                else if(e=='b')v=8;else if(e=='f')v=12;else if(e=='n')v=10;else if(e=='r')v=13;else if(e=='t')v=9;
                else break;
            }else if(!json_scalar(p,&v))break;
            if(v==0)break;
            out=json_encode(out,v);
        }
        p->token=J_ERROR;return;
    }
    if(c>='0' && c<='9'){
        uint64_t value=c-'0';bool leading_zero=c=='0';
        while(p->at<p->end && *p->at>='0' && *p->at<='9'){
            unsigned digit=*p->at++-'0';if(leading_zero || value>(UINT64_MAX-digit)/10){p->token=J_ERROR;return;}value=value*10+digit;
        }
        p->number=value;p->token=J_NUMBER;return;
    }
    if(c=='t' && p->end-p->at>=3 && p->at[0]=='r' && p->at[1]=='u' && p->at[2]=='e') {
        p->at+=3;p->token=J_TRUE;return;
    }
    if(c=='f' && p->end-p->at>=4 && p->at[0]=='a' && p->at[1]=='l' && p->at[2]=='s' && p->at[3]=='e') {
        p->at+=4;p->token=J_FALSE;return;
    }
    p->token=(c=='{'||c=='}'||c=='['||c==']'||c==':'||c==',')?(int)c:J_ERROR;
}
static inline bool json_take(json_parser *p,int token) {
    if(p->token!=token)return false;json_next(p);return true;
}
static inline bool json_separator(json_parser *p,int end) {
    if(p->token==end)return true;
    return json_take(p,','); /* outer loop permits a trailing comma */
}
#endif

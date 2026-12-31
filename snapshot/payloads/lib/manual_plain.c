#include "manual_plain.h"
#include "markdown.h"
static bool append(user_buffer *b,const char *s) {return user_append(b,s,user_strlen(s));}
static bool escaped(user_buffer *b,unsigned c) {
    const char hex[]="0123456789abcdef";char bytes[]={'\\','x',hex[(c>>4)&15],hex[c&15]};return user_append(b,bytes,4);
}
bool manual_safe_text(user_buffer *b,const char *s) {
    const unsigned char *p=(const void*)s;
    while(*p) {
        unsigned c=*p++;
        if(c=='\t'){if(!append(b,"    "))return false;}
        else if((c<32&&c!='\n')||c==127){if(!escaped(b,c))return false;}
        else if(c==0xc2&&*p>=0x80&&*p<=0x9f){if(!escaped(b,*p++))return false;}
        else if(!user_append(b,&(unsigned char){c},1))return false;
    }return true;
}
static const char *field(const manual_document *d,uint64_t n,const char *s) {return manual_at(d,manual_field(d,n,s))->text;}
static bool txt(const manual_document *d,user_buffer *out,uint64_t n,const char *s) {const char *v=field(d,n,s);return !v||manual_safe_text(out,v);}
static bool number(user_buffer *b,uint64_t n) {char bytes[20];unsigned at=20;do{bytes[--at]='0'+n%10;n/=10;}while(n);return user_append(b,bytes+at,20-at);}
static bool value(const manual_document *d,user_buffer *b,uint64_t n) {
    const manual_node *v=manual_at(d,n);
    if(v->type==M_STRING)return manual_safe_text(b,v->text);
    if(v->type==M_BOOL)return append(b,v->number?"true":"false");
    return number(b,v->number);
}
static bool spelling(const manual_document *d,user_buffer *b,uint64_t o) {
    if(manual_field(d,o,"short")&&(!append(b,"-")||!txt(d,b,o,"short")))return false;
    if(manual_field(d,o,"long")) {
        if(manual_field(d,o,"short")&&!append(b,", "))return false;
        if(!append(b,"--")||!txt(d,b,o,"long"))return false;
    }return true;
}
static bool option_ref(const manual_document *d,user_buffer *b,uint64_t c,const char *id) {
    for(uint64_t o=manual_at(d,manual_field(d,c,"options"))->first;o;o=manual_at(d,o)->next)if(user_equal(field(d,o,"id"),id))return spelling(d,b,o);
    return false;
}
static bool render_interface(const manual_document *d,uint64_t c,user_buffer *out,user_buffer *invocation,unsigned depth) {
    if((invocation->length&&!append(invocation," "))||!append(invocation,field(d,c,"id")))return false;
    uint64_t args=manual_field(d,c,"arguments"),opts=manual_field(d,c,"options"),cons=manual_field(d,c,"constraints"),kids=manual_field(d,c,"subcommands");
    if(manual_count(d,opts)&&!append(invocation," [OPTIONS]"))return false;
    if(manual_field(d,c,"policy")&&user_equal(field(d,manual_field(d,c,"policy"),"double_dash"),"terminator")&&!append(invocation," [--]"))return false;
    for(uint64_t a=manual_at(d,args)->first;a;a=manual_at(d,a)->next) {
        const manual_node *min=manual_at(d,manual_field(d,a,"min")),*max=manual_at(d,manual_field(d,a,"max"));
        if(!append(invocation,min->number?" <":" [")||!txt(d,invocation,a,"metavar")||!append(invocation,min->number?">":"]"))return false;
        if((max->type==M_NULL||max->number>1)&&!append(invocation,"..."))return false;
    }
    uint64_t path_length=invocation->length;
    if(!append(out,"SYNOPSIS\n  ")||!user_append(out,invocation->data,invocation->length))return false;
    if(manual_count(d,kids)&&!append(out," [SUBCOMMAND]"))return false;
    if(!append(out,"\n\nDESCRIPTION\n  ")||!txt(d,out,c,"summary")||!append(out,"\n"))return false;
    if(manual_count(d,args)&&!append(out,"\nARGUMENTS\n"))return false;
    for(uint64_t a=manual_at(d,args)->first;a;a=manual_at(d,a)->next) {
        if(!append(out,"  ")||!txt(d,out,a,"metavar")||!append(out," - ")||!txt(d,out,a,"summary")||!append(out," ("))return false;
        if(!txt(d,out,a,"type")||!append(out,", min ")||!value(d,out,manual_field(d,a,"min"))||!append(out,", max "))return false;
        uint64_t max=manual_field(d,a,"max");if(manual_at(d,max)->type==M_NULL){if(!append(out,"unbounded"))return false;}else if(!value(d,out,max))return false;
        uint64_t def=manual_field(d,a,"default");if(def&&(!append(out,", default ")||!value(d,out,def)))return false;
        if(!append(out,")\n"))return false;
    }
    if(manual_count(d,opts)&&!append(out,"\nOPTIONS\n"))return false;
    for(uint64_t o=manual_at(d,opts)->first;o;o=manual_at(d,o)->next) {
        if(!append(out,"  ")||!spelling(d,out,o))return false;
        if(!user_equal(field(d,o,"type"),"flag")) {
            if(!append(out," ")||!(manual_field(d,o,"metavar")?txt(d,out,o,"metavar"):txt(d,out,o,"type")))return false;
        }
        if(!append(out," - ")||!txt(d,out,o,"summary"))return false;
        uint64_t def=manual_field(d,o,"default");if(def&&(!append(out," (default ")||!value(d,out,def)||!append(out,")")))return false;
        if(manual_at(d,manual_field(d,o,"repeatable"))->number&&!append(out," (repeatable)"))return false;
        if(!append(out,"\n"))return false;
    }
    if(manual_count(d,cons)&&!append(out,"\nCONSTRAINTS (explicit options only; defaults do not count)\n"))return false;
    for(uint64_t k=manual_at(d,cons)->first;k;k=manual_at(d,k)->next) {
        uint64_t refs=manual_field(d,k,"exclusive"),r=manual_field(d,k,"requires");
        if(!append(out,"  "))return false;
        if(r) {
            if(!option_ref(d,out,c,field(d,r,"option"))||!append(out," requires all of "))return false;
            refs=manual_field(d,r,"all");
        }else if(!append(out,"At most one of "))return false;
        for(uint64_t x=manual_at(d,refs)->first;x;x=manual_at(d,x)->next) {
            if(x!=manual_at(d,refs)->first&&!append(out,", "))return false;
            if(!option_ref(d,out,c,manual_at(d,x)->text))return false;
        }
        if(!append(out,"\n"))return false;
    }
    if(manual_count(d,kids)&&!append(out,"\nSUBCOMMANDS\n"))return false;
    for(uint64_t child=manual_at(d,kids)->first;child;child=manual_at(d,child)->next) {
        if(!append(out,"\n")||!render_interface(d,child,out,invocation,depth+1))return false;
        invocation->length=path_length;
    }
    return true;
}
static bool generated(const manual_document *d,uint64_t c,const char *requested,bool external,user_buffer *out) {
    if(!append(out,"NAME\n  ")||!txt(d,out,c,"id")||!append(out," - ")||!txt(d,out,c,"summary")||!append(out,"\n"))return false;
    if(!user_equal(field(d,c,"id"),requested)&&(!append(out,"Requested identity: ")||!manual_safe_text(out,requested)||!append(out,"\n")))return false;
    if(user_equal(field(d,c,"kind"),"applet")&&(!append(out,"Dispatcher: ")||!txt(d,out,1,"default")||!append(out,"\n")))return false;
    if(external&&!append(out,"External manual\n"))return false;
    user_buffer invocation={0};
    bool ok=append(out,"\n")&&render_interface(d,c,out,&invocation,1);
    user_free(&invocation);return ok;
}

static bool section_layout(char *text,uint64_t width,bool rich,user_buffer *out,markdown_rows *rows) {
    char *at=text;
    while(*at) {
        char *start=at;while(*at&&*at!='\n')at++;
        bool more=*at!=0;if(more)*at=0;
        bool ok=*start?markdown_literal_rows(start,width,rich,*start!=' ',out,rows):markdown_blank_row(out,rows);
        if(more)*at='\n';
        if(!ok)return false;
        if(more)at++;
    }
    return true;
}
static bool prose(const manual_document *d,uint64_t c,uint64_t width,bool rich,user_buffer *out,markdown_error *error,markdown_rows *rows) {
    for(uint64_t child=manual_at(d,manual_field(d,c,"subcommands"))->first;child;child=manual_at(d,child)->next)
        if(!prose(d,child,width,rich,out,error,rows))return false;
    for(uint64_t p=manual_at(d,manual_field(d,c,"prose"))->first;p;p=manual_at(d,p)->next) {
        if(!markdown_blank_row(out,rows)||!markdown_literal_rows(field(d,p,"heading"),width,rich,true,out,rows)||
           !markdown_render_rows(field(d,p,"markdown"),width,rich,out,error,rows))return false;
    }
    return true;
}
bool manual_format(const manual_document *d,uint64_t c,const char *requested,bool external,uint64_t width,bool rich,user_buffer *out,markdown_error *error) {
    return manual_format_rows(d,c,requested,external,width,rich,out,error,0);
}
bool manual_format_rows(const manual_document *d,uint64_t c,const char *requested,bool external,uint64_t width,bool rich,user_buffer *out,markdown_error *error,markdown_rows *rows) {
    if(error)*error=(markdown_error){0};
    user_buffer sections={0};
    bool ok=generated(d,c,requested,external,&sections)&&user_append(&sections,"",1)&&section_layout((char*)sections.data,width,rich,out,rows)&&prose(d,c,width,rich,out,error,rows);
    user_free(&sections);return ok;
}
bool manual_plain(const manual_document *d,uint64_t c,const char *requested,bool external,user_buffer *out) {
    markdown_error error={0};return manual_format(d,c,requested,external,80,false,out,&error);
}

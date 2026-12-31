#include "common.h"
#include "stdin.h"
static bool whitespace(unsigned c) {
    return c==' '||(c>=9&&c<=13);
}
static void counts(unsigned mask,uint64_t l,uint64_t w,uint64_t b,const char *name) {
    if(mask&1) {
        number(l);
        text(" ");
    }
    if(mask&2) {
        number(w);
        text(" ");
    }
    if(mask&4) {
        number(b);
        text(" ");
    }
    text(name);
    text("\n");
}
int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    uint64_t c=s->argc,i=1;
    unsigned mask=0;
    #ifdef GULTALL_GENERATED_COMMAND
    if(command_get(&native_command_result,"lines")->count)mask|=1;
    if(command_get(&native_command_result,"words")->count)mask|=2;
    if(command_get(&native_command_result,"bytes")->count)mask|=4;
    #else
    for(;i<c;i++) {
        if(user_equal(v[i],"--")) {
            i++;
            break;
        }
        if(v[i][0]!='-'||!v[i][1])break;
        for(const char *p=v[i]+1;*p;p++) {
            if(*p=='l')mask|=1;
            else if(*p=='w')mask|=2;
            else if(*p=='c')mask|=4;
            else return usage("wc [-lwc] [--] <file>...");
        }
    }
    #endif
    if(!mask)mask=7;
    uint64_t first=i,tl=0,tw=0,tb=0;
    int status=0;
    static unsigned char buffer[4096];
    do {
        const char *name=i<c?v[i]:"-";
        bool stdin_input=user_equal(name,"-");
        int64_t h=stdin_input?0:open_path(name,0,GULTALL_FS_READ);
        if(h<0) {
            status=error("wc",name,h);
            continue;
        }
        uint64_t l=0,w=0,b=0;
        bool in_word=false;
        for(;;) {
            int64_t r=stdin_input?command_stdin(buffer,sizeof buffer):io(29,h,buffer,sizeof buffer,b);
            if(r<0) {
                status=error("wc",name,r);
                break;
            }
            if(!r)break;
            for(int64_t j=0;j<r;j++) {
                if(buffer[j]=='\n')l++;
                bool space=whitespace(buffer[j]);
                if(!space&&!in_word)w++;
                in_word=!space;
            }
            b+=r;
        }
        if(!stdin_input)gultall_handle_close(h);
        counts(mask,l,w,b,name);
        if(UINT64_MAX-tl<l||UINT64_MAX-tw<w||UINT64_MAX-tb<b) {
            status=error("wc","total overflow",-75);
            break;
        }
        tl+=l;
        tw+=w;
        tb+=b;
    } while(++i<c);
    if(c-first>1)counts(mask,tl,tw,tb,"total");
    command_stdin_close();
    return finish(status);
}

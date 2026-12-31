#include "common.h"
#include "../lib/environment.h"
#include "../lib/command_lookup.h"
#include "../lib/manual.h"
#include "../lib/manual_elf.h"
#include "../lib/manual_plain.h"
#include "../lib/manual_output.h"
#include "../lib/manual_pager.h"
static int diagnostic(const char *s,int status) {
    // Static messages: safe even when allocation failed or input is hostile.
    const char *parts[]={"man: ",s,"\n"};
    for(unsigned i=0;i<3;i++) {
        uint64_t n=user_strlen(parts[i]),at=0;
        while(at<n){int64_t r=gultall_stderr_write(parts[i]+at,n-at);if(r<=0||(uint64_t)r>n-at)return 1;at+=r;}
    }return status;
}
static int64_t file_read(void *context,void *buf,uint64_t n,uint64_t at) {return io(29,*(uint64_t*)context,buf,n,at);}
static int64_t read_bundle(int64_t h,user_buffer *bytes) {
    gultall_fs_metadata m;int64_t r=metadata(h,&m);if(r<0)return r;
    if(m.kind!=1)return -22;
    if(m.bytes==UINT64_MAX||!user_grow(bytes,m.bytes+1))return -12;
    uint64_t at=0;
    while(at<m.bytes) {
        r=io(29,h,bytes->data+at,m.bytes-at,at);if(r<0)return r;if(!r||(uint64_t)r>m.bytes-at)return -5;at+=r;
    }
    bytes->length=m.bytes;bytes->data[m.bytes]=0;return 0;
}
typedef struct {
    const manual_document *document;
    uint64_t entry;
    const char *identity;
    bool external;
} man_page;
static bool render_page(const void *context,uint64_t width,user_buffer *out,markdown_rows *rows) {
    const man_page *page=context;
    return manual_format_rows(page->document,page->entry,page->identity,page->external,width,true,out,0,rows);
}
int payload_main(const gultall_startup *s) {
    bool rich=!command_get(&native_command_result,"plain")->count;
    uint64_t width=80,rows=0,input_handle=0;
    gultall_seat_info input={0};
    if(rich) {
        int64_t features=gultall_console_control(3);
        rich=features>=0 && ((uint64_t)features&GULTALL_CONSOLE_FEATURE_ANSI);
    }
    if(rich) {
        int64_t columns=gultall_console_control(1),height=gultall_console_control(2);
        if(columns<=0||height<2||!manual_pager_input(s,&input))rich=false;
        else {width=(uint64_t)columns;rows=(uint64_t)height;input_handle=gultall_console_input(s);}
    }
    const char *command=((const char**)s->argv)[1],*identity=command;
    for(const char *p=command;*p;p++)if(*p=='/')identity=p+1;
    const char *applet=command_get(&native_command_result,"applet")->value;
    if(!manual_identity(identity)||(applet&&!manual_identity(applet)))return diagnostic("invalid command or applet identity",2);
    const char *path=0;uint64_t path_bytes=0;bool present=false;
    const char *const *environment=gultall_environment_strings(s);
    for(uint64_t i=0;i<gultall_environment_count(s);i++)if(gultall_env_matches((void*)environment[i],"PATH",4)){path=environment[i]+5;path_bytes=user_strlen(path);present=true;break;}
    command_lookup lookup=command_lookup_begin(command,path,path_bytes,present);
    user_buffer candidate={0},bytes={0},rendered={0};manual_document document={0};
    man_page page={.document=&document,.identity=identity};
    manual_pager_layout layout={.context=&page,.render=render_page};
    const char *message="manual not found";int status=1;bool external=false;int64_t selected=0,access_error=0;
    for(;;) {
        int next=command_lookup_next(&lookup,&candidate);if(next<0)goto oom;if(!next)break;
        int64_t h=open_path((char*)candidate.data,0,9);
        if(h==-12)goto oom;
        if(h<0){if(h!=-2&&h!=-20)access_error=h;if(lookup.explicit_path){message="cannot open executable";goto done;}continue;}
        gultall_fs_metadata m;int64_t r=metadata(h,&m);bool recognized=false;
        if(r>=0&&m.kind==1)r=manual_elf(file_read,&h,m.bytes,&bytes,&recognized);else if(r>=0)r=-8;
        gultall_handle_close(h);
        if(r==-12)goto oom;
        if(r<0) {
            if(recognized){message="malformed selected executable or metadata";goto done;}
            if(lookup.explicit_path){message="invalid executable";goto done;}
            access_error=r;continue;
        }
        selected=r+1;break;
    }
    if(selected!=2) {
        // Explicit paths must name an installed executable. Bare names can have
        // an external-only manual, even when PATH is unset.
        if(!selected&&lookup.explicit_path){message="executable not found";goto done;}
        candidate.length=0;
        if(!user_append(&candidate,"/usr/man/",9)||!user_append(&candidate,identity,user_strlen(identity))||!user_append(&candidate,"/manual.json",13))goto oom;
        int64_t h=open_path((char*)candidate.data,0,9);
        if(h==-12)goto oom;
        if(h<0){if(access_error)message="no readable executable or fallback manual";goto done;}
        int64_t r=read_bundle(h,&bytes);gultall_handle_close(h);
        if(r==-12)goto oom;if(r<0){message="cannot read external manual";goto done;}external=true;
    }
    if(!manual_parse(&document,bytes.data,bytes.length)||!manual_validate(&document)) {
        if(document.exhausted)goto oom;message="malformed command bundle";goto done;
    }
    uint64_t entry=manual_select(&document,identity,applet);
    if(!entry){message="documentation identity or applet mismatch";goto done;}
    markdown_error markup={0};
    // Validate all attached prose, including unselected applets. No presentation
    // changes until every supported construct and all output storage are funded.
    for(uint64_t i=1;i<document.nodes.length/sizeof(manual_node);i++) {
        const manual_node *node=manual_at(&document,i);
        if(node->key&&user_equal(node->key,"markdown")&&node->type==M_STRING) {
            user_buffer checked={0};bool ok=markdown_render(node->text,80,false,&checked,&markup);user_free(&checked);
            if(!ok){if(!markup.message)goto oom;message="invalid manual markup";goto done;}
        }
    }
    page.entry=entry;page.external=external;
    if(!manual_format_rows(&document,entry,identity,external,width,rich,&rendered,&markup,rich?&layout.rows:0)) {
        if(!markup.message)goto oom;message="invalid manual markup";goto done;
    }
    {
        manual_output_result result=rich?manual_pager(&rendered,input_handle,width,rows,&input,"man","  Space/PgDn PgUp arrows q:quit",&layout):manual_output(&rendered,false);
        status=manual_output_status(result);
    }
    // Output module has already reported operation/restoration failures, without
    // allocating; never replace restoration status 3 with a diagnostic outcome.
    if(input_handle)gultall_handle_close(input_handle);
    user_free(&layout.rows.positions);
    manual_clear(&document);user_free(&rendered);user_free(&bytes);user_free(&candidate);return status;
    oom:message="insufficient memory";
    done:if(input_handle)gultall_handle_close(input_handle);user_free(&layout.rows.positions);manual_clear(&document);user_free(&rendered);user_free(&bytes);user_free(&candidate);
    return status?diagnostic(message,status):0;
}

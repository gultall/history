#include "common.h"

static int64_t append_target(const char *path) {
    int64_t handle = open_path(path, GULTALL_FS_APPEND, GULTALL_FS_WRITE);
    if (handle != -2) return handle;
    handle = open_path(path, GULTALL_FS_APPEND | GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    return handle == -17 ? open_path(path, GULTALL_FS_APPEND, GULTALL_FS_WRITE) : handle;
}

int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    uint64_t c=s->argc;
    int64_t i=operands(c,v);
    if(i<0||(uint64_t)i+2!=c)return usage("write [--append] [--] <path> <text>");
    bool append = command_get(&native_command_result, "append")->count != 0;
    int64_t h = append ? append_target(v[i]) : destination(v[i]);
    if(h<0)return error("write",v[i],h);
    int status=0;
    int64_t r = append ? 0 : truncate_file(h);
    if(r<0)status=error("write",v[i],r);
    else {
        uint64_t len=user_strlen(v[i+1]);
        r=io(30,h,(void*)v[i+1],len,0);
        if(r<0||(uint64_t)r!=len)status=error("write",v[i],r<0?r:-5);
    }
    gultall_handle_close(h);
    return status;
}

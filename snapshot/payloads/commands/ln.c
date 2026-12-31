#include "common.h"

int payload_main(const gultall_startup *startup) {
    if(!command_get(&native_command_result,"symbolic")->count)
        return usage("ln -s [--] TARGET LINK");
    const char **argv=(void*)startup->argv;
    const char *target=argv[1], *link=argv[2];
    gultall_fs_symlink_desc descriptor={
        sizeof descriptor,1,0,PTR(target),user_strlen(target),PTR(link),user_strlen(link)
    };
    int64_t result=gultall_fs_symlink(PTR(&descriptor));
    return result<0?error("ln",link,result):0;
}

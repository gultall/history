/* Optional native console regression driver. The guest produces every row. */
#include "commands/common.h"
int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    uint64_t lines=170;
    if(s->argc>2||(s->argc==2&&!decimal(v[1],&lines)))return usage("scroll_probe [lines]");
    for(uint64_t i=0;i<lines;i++) {
        if(!text("M14 scroll row=")||!number(i)||!text("\n"))return 1;
    }
    text("M14 scroll complete\n");
    return finish(0);
}

#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include "../payloads/lib/markdown.h"
static long live,remaining=-1;
int64_t gultall_test_raw(uint64_t call,uint64_t a,uint64_t b,uint64_t c) {
    (void)c;
    if(call==3){if(!remaining)return -12;if(remaining>0)remaining--;void *p=malloc(b);if(!p)return -12;live++;return (int64_t)(uintptr_t)p;}
    if(call==4){free((void*)(uintptr_t)a);live--;return 0;}
    abort();
}
int main(int argc,char **argv) {
    assert(argc==3);char *input=0;size_t size=0;ssize_t n=getdelim(&input,&size,0,stdin);assert(n>=0);
    const char *fail=getenv("FAIL_AFTER");if(fail)remaining=strtol(fail,0,10);
    user_buffer output={0};markdown_error error={0};
    bool ok=markdown_render(input,strtoul(argv[1],0,10),atoi(argv[2]),&output,&error);
    if(ok)fwrite(output.data,1,output.length,stdout);
    else fprintf(stderr,"%s\n",error.message?error.message:"insufficient memory");
    user_free(&output);free(input);assert(live==0);return ok?0:1;
}

/* Build-time validator uses exactly the guest semantic parser. */
#include <stdio.h>
#include <stdlib.h>
#include "../payloads/lib/markdown.h"
int64_t gultall_test_raw(uint64_t call,uint64_t a,uint64_t b,uint64_t c) {
    (void)c;
    if(call==3){void *p=malloc(b);return p?(int64_t)(uintptr_t)p:-12;}
    if(call==4){free((void*)(uintptr_t)a);return 0;}
    abort();
}
int main(void) {
    user_buffer input={0},output={0};int c;
    while((c=getchar())!=EOF){unsigned char ch=c;if(!user_append(&input,&ch,1))return 2;}
    if(!user_append(&input,"",1))return 2;
    markdown_error e={0};bool ok=markdown_render((char*)input.data,80,false,&output,&e);
    if(!ok)fprintf(stderr,"byte %llu: %s\n",(unsigned long long)e.offset,e.message?e.message:"insufficient memory");
    user_free(&output);user_free(&input);return ok?0:1;
}

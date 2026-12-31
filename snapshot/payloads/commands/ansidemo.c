/* Native ANSI/font qualification through ordinary call 0, invoked by the shell. */
#include "common.h"
static bool raw(const char *s) {
    uint64_t n=user_strlen(s),at=0;
    while(at<n) {
        int64_t r=gultall_console_write(PTR(s+at),n-at);
        if(r<=0)return false;
        at+=(uint64_t)r;
    }
    return true;
}
static bool pause_view(void) {
    gultall_wait_result result={0};
    gultall_wait_desc d={64,1,1,0,0,gultall_monotonic_time()+3000000000ULL,PTR(&result),0};
    return gultall_process_wait(PTR(&d))==-110;
}
int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    if(s->argc>2)return usage("ansidemo [palette|font|controls|scroll|cursor|split|incomplete|recover]");
    const char *mode=s->argc==2?v[1]:"palette";
    if(user_equal(mode,"recover"))return raw("\x18\x1b[0m\x1b[?25h\nANSI recovered\n")?0:1;
    if(user_equal(mode,"incomplete"))return raw("\x1b[3")?0:1;
    if(!user_equal(mode,"palette")&&!user_equal(mode,"font")&&
       !user_equal(mode,"controls")&&!user_equal(mode,"scroll")&&
       !user_equal(mode,"cursor")&&!user_equal(mode,"split"))
        return usage("ansidemo [palette|font|controls|scroll|cursor|split|incomplete|recover]");
    if(!raw("\x1b" "c\x1b[?25l"))return 1;
    if(user_equal(mode,"palette")) {
        text("ANSI M15a: normal / bold / background\n");
        for(uint64_t i=0;i<16;i++) {
            text("\x1b[");number(i<8?30+i:90+i-8);text("mRegular 0O 1Il {} []  ");
            text("\x1b[1mBold 0O 1Il {} []  \x1b[22;37;");
            number(i<8?40+i:100+i-8);text("m background \x1b[0m\n");
        }
        text("Defaults restored. Bright colors and bold are independent.\n");
    } else if(user_equal(mode,"font")) {
        for(unsigned weight=0;weight<2;weight++) {
            text(weight?"\x1b[1mBold: 0O 1Il {} [] ` ' , . ; : ! | / \\\n":"Regular: 0O 1Il {} [] ` ' , . ; : ! | / \\\n");
            for(unsigned c=32;c<127;c++) {
                char b=(char)c;put(&b,1);
                if((c-31)%40==0)text("\n");
            }
            text("\n\x1b[0m");
        }
    } else if(user_equal(mode,"controls")) {
        text("\x1b[2;5HABCDE\x1b[2DXY\x1b[1AZ\x1b[1B\x1b[1C!\x1b[2;1H\x1b[4C\x1b[1K");
        text("\x1b[4;1Hdiscard\x1b[4;1H\x1b[2K\x1b[6;1Hdiscard\x1b[6;1H\x1b[J");
        text("\x1b[4;1HANSI controls complete\x1b[5;1H");
    } else if(user_equal(mode,"scroll")) {
        for(unsigned i=0;i<160;i++) {
            text(i%2?"\x1b[1;93;44m":"\x1b[22;32;45m");
            text("ANSI scroll ");number(i);text(" 0O 1Il {} []\n");
        }
        text("\x1b[0mANSI scroll complete\n");
    } else if(user_equal(mode,"cursor")) {
        if(!raw("hidden cursor\x1b[2;2H")||!pause_view())return 1;
        if(!raw("\x1b[?25h")||!pause_view())return 1;
        text("\x1b[?25l\x1b[4;1HANSI cursor complete\n");
    } else if(user_equal(mode,"split")) {
        const char *sequence="\x1b[1;91;44mSPLIT\x1b[22;39;49m normal\n";
        for(uint64_t i=0;sequence[i];i++)
            if(gultall_console_write(PTR(sequence+i),1)!=1)return 1;
        text("\x1b[999999999A\x1b[38;5;31m\x1b[1:2m\x1b[?999h");
        text("\x1b]ignored title\x07\x1bPignored string\x1b\\ANSI recovery complete\n");
    } else return usage("ansidemo [palette|font|controls|scroll|cursor|split|incomplete|recover]");
    text("\x1b[0m\x1b[?25h");
    return finish(0);
}

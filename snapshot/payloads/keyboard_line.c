/* Ordinary VFS-loaded direct keyboard consumer. All mutable state is owned by
 * this process's sole continuation. See docs/M11c-IMPLEMENTATION.md. */
#include "keyboard_layout.h"
#include "user_memory.h"
#include "user_log.h"
#define PTR(x) ((uint64_t)(x))
 #ifndef SHELL_CONSUMER
void *memcpy(void *d, const void *s, __SIZE_TYPE__ n) {
    unsigned char *a=d; const unsigned char *b=s; while(n--) *a++=*b++; return d;
}
void *memset(void *d, int v, __SIZE_TYPE__ n) {
    unsigned char *a=d; while(n--) *a++=(unsigned char)v; return d;
}
#endif
static user_log diagnostic_log;
static bool write_all(const void *data, uint64_t n) {
    return user_log_write(&diagnostic_log,data,n);
}
#define SAY(s) write_all(s,sizeof(s)-1)
static bool number(uint64_t n) {
    char digits[20]; unsigned at=20;
    do { digits[--at]='0'+n%10; n/=10; } while(n);
    return write_all(digits+at,20-at);
}
static uint64_t source;
static void diagnostic(const char *text, uint64_t n) {
#ifdef SEAT_CONSUMER
    SAY("keyboard seat=");
#else
    SAY("keyboard source=");
#endif
    number(source); SAY(": "); write_all(text,n); SAY("\n");
}
#define DIAG(s) diagnostic(s,sizeof(s)-1)
typedef struct { unsigned char *data; uint64_t capacity, length; } buffer;
/* Replacement is funded before ownership changes. Failure preserves old storage.
 * Eager mappings keep every user output resident; release uses exact region size. */
static bool grow(buffer *b, uint64_t need) {
    if(need<=b->capacity) return true;
    uint64_t n=b->capacity ? b->capacity : 4096;
    while(n<need) { if(n>UINT64_MAX/2) return false; n*=2; }
    int64_t addr=gultall_allocate(0,n,3);
    if(addr<=0) return false;
    unsigned char *p=(void*)(uint64_t)addr;
    if(b->length)memcpy(p,b->data,b->length);
    if(b->data && gultall_release(PTR(b->data),b->capacity)!=0) {
        gultall_release(PTR(p),n); return false;
    }
    b->data=p; b->capacity=n; return true;
}
static void free_buffer(buffer *b) {
    if(b->data) gultall_release(PTR(b->data),b->capacity);
    *b=(buffer){0};
}
#ifndef SEAT_CONSUMER
static uint64_t input_authority;
static int64_t open_path(const void *path,uint64_t n,uint64_t flags,uint64_t rights) {
    gultall_fs_open_authorized_desc d={{56,2,flags,PTR(path),n,rights},input_authority}; return gultall_fs_open(PTR(&d));
}
/* Count all supported, currently openable keyboard sources, even after finding
 * the selected ID. No count or pathname population bound. Candidate handles and
 * enumeration/path storage remain private and are closed on every exit. */
static int64_t discover(uint64_t selected,gultall_input_info *chosen) {
    enum { DEV_PREFIX_BYTES = sizeof("/dev/") - 1 };
    int64_t dir=open_path("/dev",sizeof("/dev")-1,GULTALL_FS_DIRECTORY,GULTALL_FS_ENUMERATE);
    int64_t result=-1; uint64_t count=0,cookie=0; buffer path={0};
    if(dir<0 || !grow(&path,4096)) goto done;
    memcpy(path.data,"/dev/",DEV_PREFIX_BYTES);
    for(;;) {
        gultall_fs_entry e={0};
        gultall_fs_enumerate_desc d={64,1,0,(uint64_t)dir,cookie,
            PTR(path.data+DEV_PREFIX_BYTES),path.capacity-DEV_PREFIX_BYTES,PTR(&e)};
        int64_t r=gultall_fs_enumerate(PTR(&d));
        if(r==-34) {
            if(path.capacity>UINT64_MAX/2) goto done;
            path.length=DEV_PREFIX_BYTES;
            if(!grow(&path,path.capacity*2)) goto done;
            continue;
        }
        if(r<0) goto done;
        if(!r) break;
        if(e.name_bytes>path.capacity-DEV_PREFIX_BYTES || e.next_cookie<=cookie) goto done;
        cookie=e.next_cookie;
        if(e.kind!=GULTALL_FS_DEVICE_KIND) continue;
        int64_t h=open_path(path.data,DEV_PREFIX_BYTES+e.name_bytes,0,GULTALL_FS_READ|GULTALL_FS_METADATA);
        if(h==-2 || h==-19) continue; /* candidate disappeared */
        if(h<0) goto done;
        gultall_input_info info={.size=64,.version=1};
        gultall_input_caps caps={.size=144,.version=1};
        int64_t a=gultall_input_get_info((uint64_t)h,&info);
        int64_t b=a==0?gultall_input_get_caps((uint64_t)h,&caps):a;
        bool keyboard=a==0 && b==0 && info.source && info.flags==3 &&
            info.record_bytes==sizeof(gultall_input_event) && info.key_bytes==96 &&
            info.capacity && caps.source==info.source && caps.types==3 &&
            caps.flags==2 && !caps.reserved && (caps.keys[28/8]&(1u<<(28%8))) &&
            (caps.keys[30/8]&(1u<<(30%8)));
        if(keyboard) {
            if(count==UINT64_MAX) { gultall_handle_close((uint64_t)h); goto done; }
            count++;
            if(info.source==selected || (selected==0 && result<0)) {
                if(result>0) gultall_handle_close((uint64_t)result);
                result=h; *chosen=info;
                SAY("keyboard: selected "); write_all(path.data,DEV_PREFIX_BYTES+e.name_bytes);
                SAY(" source="); number(info.source); SAY("\n");
                continue;
            }
        }
        gultall_handle_close((uint64_t)h);
        if((a<0 && a!=-25 && a!=-19) || (b<0 && b!=-25 && b!=-19)) goto done;
    }
    SAY("keyboard: found "); number(count); SAY(" keyboard device(s)\n");
    if(!count) SAY("keyboard: ERROR no keyboard found\n");
    else if(result<0) { DIAG("ERROR selected keyboard not found"); }
    goto cleanup;
done:
    if(result>0) gultall_handle_close((uint64_t)result);
    result=-1;
    DIAG("ERROR keyboard discovery failed");
cleanup:
    if(dir>0) gultall_handle_close((uint64_t)dir);
    free_buffer(&path); return result;
}
#endif
#ifdef LINE_TEST
/* Qualification controls affect timing/allocation only, never key records or
 * translation. The production consumer uses identical processing paths. */
static void checkpoint(uint64_t stage,uint64_t value) { gultall_raw(0x14f,stage,source,value); }
#else
static void checkpoint(uint64_t stage,uint64_t value) { (void)stage; (void)value; }
#endif
#ifdef SHELL_CONSUMER
// The shell owns lock-toggle policy; the kernel transports only the desired
// mask. Failure is diagnostic and must never make otherwise usable input fatal.
static void update_leds(uint64_t h,const keyboard_keys *keys) {
    static bool failed;
    uint64_t mask=(keys->num?GULTALL_LED_NUM:0)|(keys->caps?GULTALL_LED_CAPS:0);
    if(gultall_input_set_leds(h,mask)<0 && !failed) {
        failed=true;DIAG("keyboard indicators unavailable; input remains active");
    }
}
#endif
#ifdef SEAT_CONSUMER
#include "seat_keyboard.h"
static bool synchronize(uint64_t h,keyboard_keys *keys,uint64_t *seq,uint64_t *time,
                        bool loss,uint64_t *loss_generation) {
    if(seat_resnapshot(h,keys,seq,time,loss_generation)!=0)return false;
#ifdef SHELL_CONSUMER
    update_leds(h,keys);
#endif
    if(loss)DIAG("resynchronized seat; Caps Lock and Num Lock reset off");
    return true;
}
#else
static bool synchronize(uint64_t h,keyboard_keys *keys,uint64_t *seq,uint64_t *time,
                        bool loss,uint64_t *loss_generation) {
    (void)loss_generation;
    gultall_input_state s={.size=144,.version=1};
    int64_t r;
    do { r=gultall_input_sync(h,&s); if(r==-11) __asm__ volatile("pause"); } while(r==-11);
    if(r!=0) { DIAG("ERROR synchronization failed or device disappeared"); return false; }
    if(s.source!=source || s.flags!=2 || (s.modifiers&~255u)) {
        DIAG("ERROR invalid snapshot"); return false;
    }
    memcpy(keys->held,s.keys,sizeof keys->held); keys->caps=false; keys->num=false;
    *seq=s.sequence; *time=0;
    if(loss) DIAG("resynchronized observed state; Caps Lock and Num Lock reset off");
    return true;
}
/* Full-report validation precedes editing/echo, including modifier coherence.
 * seq/time retain only completed boundaries. Partial reports have no effects. */
static bool valid_report(const gultall_input_event *e,uint64_t n,const keyboard_keys *keys,
                         uint64_t seq,uint64_t time) {
    if(!n || seq==UINT64_MAX || e[0].sequence!=seq+1 || e[0].time_ns<time) return false;
    keyboard_keys trial=*keys;
    for(uint64_t i=0;i<n;i++) {
        if(e[i].source!=source || e[i].flags || e[i].sequence!=e[0].sequence ||
           e[i].time_ns!=e[0].time_ns) return false;
        if(i==n-1) { if(e[i].type!=0 || e[i].code!=0 || e[i].value!=0) return false; }
        else {
            if(e[i].type!=1 || e[i].code>=768 || e[i].value<0 || e[i].value>2) return false;
            keyboard_key(&trial,e[i].code,e[i].value);
        }
        unsigned mods=0;
        static const unsigned codes[]={42,54,29,97,56,100,125,126};
        for(unsigned j=0;j<8;j++) if(key_held(&trial,codes[j])) mods|=1u<<j;
        if(e[i].modifiers!=mods) return false;
    }
    return true;
}
#endif
#ifdef SHELL_CONSUMER
int shell_input(const gultall_startup *startup) {
#else
int payload_main(const gultall_startup *startup) {
#endif
    if(!gultall_startup_valid(startup)) { SAY("keyboard: ERROR startup record\n"); return 0; }
#ifndef SEAT_CONSUMER
    if(!gultall_expect_grants(startup,1,8,25)) { SAY("keyboard: ERROR grant contract\n"); return 1; }
    input_authority=gultall_grant(startup,0);
    source=gultall_argument(startup);
    if(startup->argc==3) {
        const char **argv=(void*)startup->argv;
        if(!user_equal(argv[1],"--source"))return 1;
        const unsigned char *p=(void*)argv[2];source=0;
        if(!*p)return 1;
        while(*p) {if(*p<'0'||*p>'9'||source>(UINT64_MAX-(*p-'0'))/10)return 1;source=source*10+(*p++-'0');}
        if(!source)return 1;
    }else if(startup->argc!=1 && startup->argc!=2)return 1;
    checkpoint(0,0); /* optional held-key-before-open barrier */
    gultall_input_info info={0}; int64_t handle=discover(source,&info);
    if(handle<0) { checkpoint(9,0); return 1; }
    source=info.source;
#else
#ifdef SHELL_CONSUMER
    int64_t handle=(int64_t)gultall_console_input(startup);
    if(handle<=0) { DIAG("ERROR console grant contract");return 1; }
#else
    int64_t handle=0;
    const gultall_startup_grant *grants=(void*)startup->grants;
    for(uint64_t i=0;i<startup->grant_count;i++)if(grants[i].type==10&&(grants[i].rights&GULTALL_SEAT_CONSUME))handle=grants[i].handle;
    if(handle<=0){DIAG("ERROR seat grant contract");return 1;}
#endif
    gultall_seat_info info={.size=64,.version=1};
    if(gultall_seat_get_info(handle,&info)!=0 || info.record_bytes!=40 || !info.capacity)return 1;
    source=info.seat;
#endif
    uint64_t h=(uint64_t)handle,sequence=0,time=0,used=0,lines=0;
    int status=0;
    uint64_t *loss_generation=0;
    keyboard_keys keys={0}; buffer report={0},line={0}; bool discard=false;
#ifdef SEAT_CONSUMER
    seat_paste paste={0};
#endif
#ifdef SHELL_CONSUMER
    shell_history history={0};
    uint64_t cursor=0;
    bool editing=false;
    uint64_t last_loss=0;
    loss_generation=&last_loss;
#endif
    if(info.capacity>UINT64_MAX/sizeof(gultall_input_event) ||
       !grow(&report,info.capacity*sizeof(gultall_input_event)) || !grow(&line,4096)) {
        DIAG("ERROR initial storage allocation failed"); goto cleanup;
    }
    if(!synchronize(h,&keys,&sequence,&time,false,loss_generation)) goto cleanup;
    (void)gultall_startup_report(0,(uint64_t)"Keyboard input ready",20);
    DIAG("ready (US ASCII; observed state only)"); checkpoint(1,sequence);
#ifdef SHELL_CONSUMER
    shell_prompt();
#endif
    for(;;) {
#ifdef SHELL_CONSUMER
        bool resnapshot=false;
        gultall_seat_entry suffix_source;
        uint8_t suffix_suppression[GULTALL_INPUT_KEY_BYTES];
#endif
        /* A single-record request deliberately exercises split-report assembly
         * without making a maximum report size part of the consumer ABI. */
        gultall_input_event event;
        gultall_fs_io_desc io={56,1,0,h,PTR(&event),sizeof event,0};
        int64_t r=gultall_fs_read(PTR(&io));
        if(r==-19) { DIAG("device disappeared; partial line discarded"); break; }
        if(r==-75) goto lost;
        if(r==-11) continue;
        if(r!=(int64_t)sizeof event) { DIAG("ERROR input read failed"); break; }
#ifdef SEAT_CONSUMER
        if(event.type==GULTALL_EV_PASTE) {
            if(used || !seat_paste_record(&paste,&event,&sequence,&time))goto lost;
            continue;
        }
        if(paste.active)goto lost;
#endif
        if(used>=info.capacity) goto lost;
        ((gultall_input_event*)report.data)[used++]=event;
        if(used==1 && event.type==1) checkpoint(6,line.length);
        if(event.type!=0 || event.code!=0) continue;
        gultall_input_event *events=(void*)report.data;
        if(!valid_report(events,used,&keys,sequence,time)) goto lost;
        for(uint64_t i=0;i+1<used;i++) {
#ifdef SHELL_CONSUMER
            bool caps_before=keys.caps,num_before=keys.num;
            unsigned ch=resnapshot?seat_report_key(&keys,&events[i],&suffix_source,suffix_suppression)
                                  :seat_key(&keys,&events[i]);
#elif defined(SEAT_CONSUMER)
            unsigned ch=seat_key(&keys,&events[i]);
#else
            unsigned ch=keyboard_key(&keys,events[i].code,events[i].value);
#endif
#ifdef SHELL_CONSUMER
            if(keys.caps!=caps_before || keys.num!=num_before)update_leds(h,&keys);
            if(ch==KEYBOARD_ESCAPE) {
                uint64_t old=line.length;
                bool abandoned=discard;
                line.length=cursor=0;discard=false;history_reset(&history);
                // Allocation/loss diagnostics may already have moved the cursor.
                // Recovery must not erase those diagnostics as though input.
                if(abandoned){SAY("\n");user_log_flush(&diagnostic_log);shell_prompt();}
                else if(editing) {
                    if(!shell_edit_display(line.data,0,0))goto cleanup;
                }
                else shell_redraw(old,line.data,0);
                if(abandoned)editing=false;
                continue;
            }
            if(ch==KEYBOARD_LEFT || ch==KEYBOARD_RIGHT) {
                if(!discard && ((ch==KEYBOARD_LEFT && cursor) ||
                                (ch==KEYBOARD_RIGHT && cursor<line.length))) {
                    uint64_t next=ch==KEYBOARD_LEFT?cursor-1:cursor+1;
                    if(shell_edit_display(line.data,line.length,next)) {
                        cursor=next;
                        editing=true;
                    }
                }
                continue;
            }
            if(ch==KEYBOARD_UP || ch==KEYBOARD_DOWN) {
                if(!discard) {
                    uint64_t old=line.length;
                    user_buffer edit={line.data,line.length,line.capacity};
                    int changed=history_move(&history,ch==KEYBOARD_UP,&edit);
                    line.data=edit.data;line.length=edit.length;line.capacity=edit.capacity;
                    if(changed<0) {
                        SAY("\n");DIAG("history recall allocation failed; input preserved");
                        shell_prompt();write_all(line.data,line.length);user_log_flush(&diagnostic_log);
                        if(editing && !shell_edit_display(line.data,line.length,cursor))goto cleanup;
                    } else if(changed) {
                        cursor=line.length;
                        if(editing) {
                            if(!shell_edit_display(line.data,line.length,cursor))goto cleanup;
                        }
                        else shell_redraw(old,line.data,line.length);
                    }
                }
                continue;
            }
            // Translation has already updated held state. Ctrl+D is a shell
            // editing policy; it does not change the ordinary keyboard demo.
            if(events[i].code==32 && (events[i].modifiers&12) && !(events[i].modifiers&240) && events[i].value==1) {
                if(!discard && !line.length) { SAY("\n");user_log_flush(&diagnostic_log);gultall_exit_status(shell_status()); }
                continue;
            }
#endif
            if(ch==10) {
#ifdef SHELL_CONSUMER
                if(!SAY("\n") || !user_log_flush(&diagnostic_log)) goto cleanup;
#else
                if(!discard && (!write_all(line.data,line.length) || !SAY("\n"))) goto cleanup;
#endif
#ifdef SHELL_CONSUMER
                if(!discard) {
                    if(!history_record(&history,line.data,line.length))DIAG("history allocation failed; command not recorded");
                    shell_line_result result=shell_line(line.data,line.length);
                    if(result==SHELL_LINE_STOP) {status=1;goto cleanup;}
                    if(result==SHELL_LINE_ISOLATED) {
                        // Drop the shell's already-read suffix as part of the
                        // child's explicit isolation boundary.
                        used=0;line.length=cursor=0;editing=false;discard=false;history_reset(&history);
                        if(!synchronize(h,&keys,&sequence,&time,false,loss_generation)) {
                            DIAG("ERROR foreground resynchronization failed");goto cleanup;
                        }
                        shell_prompt();checkpoint(2,++lines);goto next_report;
                    }
                    if(result==SHELL_LINE_PRESERVE) {
                        // Keep the source state for the already-read suffix.
                        // SYNC installs the boundary of the later, queued input.
                        if(!resnapshot) {
                            gultall_seat_entry *entry=find_source(events[i].source);
                            suffix_source=*entry;
                            memcpy(suffix_suppression,seat_suppression(entry),sizeof suffix_suppression);
                        }
                        resnapshot=true;
                        uint64_t previous_loss=last_loss;
                        bool caps=keys.caps,num=keys.num;
                        if(seat_resnapshot(h,&keys,&sequence,&time,loss_generation)!=0) {
                            DIAG("ERROR foreground resynchronization failed");goto cleanup;
                        }
                        if(last_loss!=previous_loss)goto lost;
                        keys.caps=caps;keys.num=num;
                        update_leds(h,&keys);
                    }
                    shell_prompt();
                } else {history_reset(&history);shell_prompt();}
                cursor=0;editing=false;
#endif
                line.length=0; discard=false; checkpoint(2,++lines);
            } else if(!discard && ch==8) {
#ifdef SHELL_CONSUMER
                if(cursor) {
                    cursor--;
                    for(uint64_t j=cursor;j+1<line.length;j++)line.data[j]=line.data[j+1];
                    line.length--;
                    if(editing) {
                        if(!shell_edit_display(line.data,line.length,cursor))goto cleanup;
                    }
                    else if(!SAY("\b") || !user_log_flush(&diagnostic_log))goto cleanup;
                }
#else
                if(line.length)line.length--;
#endif
            } else if(!discard && ch) {
                checkpoint(3,line.length);
                bool funded=line.length!=UINT64_MAX && grow(&line,line.length+1);
                checkpoint(5,funded);
                if(!funded) {
                    line.length=0; discard=true;
#ifdef SHELL_CONSUMER
                    cursor=0;editing=false;
                    SAY("\n");
#endif
                    DIAG("line allocation failed; discarding through Enter");
                    checkpoint(7,0);
                } else {
#ifdef SHELL_CONSUMER
                    for(uint64_t j=line.length;j>cursor;j--)line.data[j]=line.data[j-1];
                    line.data[cursor++]=(unsigned char)ch;
                    line.length++;
                    if(editing) {
                        if(!shell_edit_display(line.data,line.length,cursor))goto cleanup;
                    }
                    else if(!write_all(&line.data[cursor-1],1) || !user_log_flush(&diagnostic_log))goto cleanup;
#else
                    line.data[line.length++]=(unsigned char)ch;
#endif
                }
            }
        }
#ifdef SHELL_CONSUMER
        if(!resnapshot)
#endif
        { sequence=event.sequence; time=event.time_ns; }
        used=0;
#ifdef SHELL_CONSUMER
next_report:
#endif
        continue;
lost:
#ifdef SEAT_CONSUMER
        paste.active=false;
#endif
#ifdef SHELL_CONSUMER
        SAY("\n");
#endif
        DIAG("input loss; partial report and line discarded");
        /* Loss cannot satisfy an outstanding discard-through-Enter boundary. */
        used=0; line.length=0;
#ifdef SHELL_CONSUMER
        cursor=0;editing=false;
        history_reset(&history);
#endif
#ifdef SHELL_CONSUMER
        if(resnapshot) {
            update_leds(h,&keys);
            DIAG("resynchronized seat; Caps Lock and Num Lock reset off");
        } else
#endif
        if(!synchronize(h,&keys,&sequence,&time,true,loss_generation)) break;
#ifdef SHELL_CONSUMER
        shell_prompt();
#endif
        checkpoint(4,sequence);
    }
cleanup:
#ifdef SHELL_CONSUMER
    history_free(&history);
#endif
    gultall_handle_close(h); free_buffer(&report); free_buffer(&line); checkpoint(9,lines);

#ifdef SEAT_CONSUMER
    user_free(&inventory);user_free(&suppressed);
#endif
    return status;
}

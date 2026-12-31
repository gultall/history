#include "manual_pager.h"
#include "../seat_keyboard.h"

bool manual_pager_input(const gultall_startup *s,gultall_seat_info *info) {
    if(!gultall_startup_valid(s))return false;
    uint64_t handle=gultall_console_input(s);
    if(!handle)return false;
    *info=(gultall_seat_info){.size=64,.version=1};
    return gultall_seat_get_info(handle,info)==0 && info->seat &&
        info->record_bytes==sizeof(gultall_input_event) && info->capacity && info->flags==2;
}

/* Decimal storage is bounded by u64's 20 digits, independent of grid size. */
static char *decimal(char *at,uint64_t n) {
    char reversed[20];unsigned count=0;
    do {reversed[count++]='0'+n%10;n/=10;}while(n);
    while(count)*at++=reversed[--count];
    return at;
}
static bool position(uint64_t row) {
    char control[32],*end=control;
    *end++='\x1b';*end++='[';end=decimal(end,row);
    *end++=';';*end++='1';*end++='H';
    return manual_bytes((void*)control,(uint64_t)(end-control));
}
static bool paint(const user_buffer *text,const uint64_t *offsets,uint64_t count,
                  uint64_t top,uint64_t columns,uint64_t rows,const char *name,const char *hints) {
    if(!manual_direct("\x1b[?25l"))return false;
    for(uint64_t row=0;row<rows-1;row++) {
        if(!position(row+1)||!manual_direct("\x1b[0m\x1b[2K"))return false;
        if(top<count && row<count-top) {
            uint64_t line=top+row,start=offsets[line],end=offsets[line+1];
            if(end>start && text->data[end-1]=='\n')end--;
            if(!manual_bytes(text->data+start,end-start))return false;
        }
    }
    if(!position(rows)||!manual_direct("\x1b[0m\x1b[2K\x1b[1;37;44m"))return false;
    char status[160],*end=status;
    const char *label=name;while(*label)*end++=*label++;
    label=" rows ";while(*label)*end++=*label++;
    end=decimal(end,count?top+1:0);*end++='-';
    uint64_t visible=count-top<rows-1?count-top:rows-1;
    end=decimal(end,top+visible);*end++='/';end=decimal(end,count);
    label=hints;while(*label && end<status+sizeof status)*end++=*label++;
    uint64_t n=(uint64_t)(end-status);
    // Leave the last cell unused: eager wrapping on the bottom row scrolls.
    if(n>=columns)n=columns-1;
    return manual_bytes((void*)status,n)&&manual_direct("\x1b[0m\x1b[?25h");
}
static int64_t snapshot(uint64_t handle,keyboard_keys *keys,uint64_t *seq,uint64_t *time,user_buffer *ignored) {
    int64_t r=seat_synchronize(handle,keys,seq,time);
    if(r)return r;
    if(inventory_count>UINT64_MAX/GULTALL_INPUT_KEY_BYTES ||
       !user_grow(ignored,inventory_count*GULTALL_INPUT_KEY_BYTES))return -12;
    gultall_seat_entry *entries=(void*)inventory.data;
    for(uint64_t i=0;i<inventory_count;i++)
        for(unsigned j=0;j<GULTALL_INPUT_KEY_BYTES;j++)
            ignored->data[i*GULTALL_INPUT_KEY_BYTES+j]=entries[i].keys[j];
    return 0;
}
static unsigned action(const gultall_input_event *e,keyboard_keys *keys,user_buffer *ignored) {
    gultall_seat_entry *entry=find_source(e->source);
    if(e->type!=1 || (entry->flags&GULTALL_SEAT_SOURCE_POINTER)){
        (void)seat_key(keys,e);return 0;
    }
    uint64_t i=(uint64_t)(entry-(gultall_seat_entry*)inventory.data);
    unsigned char *blocked=ignored->data+i*GULTALL_INPUT_KEY_BYTES+e->code/8;
    unsigned char bit=1u<<(e->code%8);
    bool held=(entry->keys[e->code/8]&bit)!=0;
    bool suppress=(*blocked&bit)!=0;
    if(e->value==0)*blocked&=(unsigned char)~bit;
    unsigned ch=seat_key(keys,e);
    if(suppress || !e->value || (e->value==1&&held) || (e->value==2&&!held) || (e->modifiers&252))return 0;
    if(e->code==103||e->code==108||e->code==104||e->code==109)return e->code;
    return ch=='q'||ch=='Q'?'q':ch==' '?' ':0;
}
static void diagnostic(const char *name,const char *message) {
    manual_diagnostic(name);manual_diagnostic(": ");manual_diagnostic(message);
}
static bool index_rows(const user_buffer *text,user_buffer *index,uint64_t *count) {
    uint64_t start=0;
    *count=0;
    while(start<text->length) {
        if(!user_append(index,&start,sizeof start))return false;
        (*count)++;
        while(start<text->length && text->data[start++]!='\n'){}
    }
    return user_append(index,&start,sizeof start);
}
static uint64_t page_limit(uint64_t count,uint64_t rows) {
    uint64_t page=rows>1?rows-1:1;
    return count>page?count-page:0;
}
static uint64_t find_position(const markdown_position *positions,uint64_t count,markdown_position anchor) {
    uint64_t lo=0,hi=count;
    while(lo<hi) {
        uint64_t mid=lo+(hi-lo)/2;
        markdown_position row=positions[mid];
        if(row.block<anchor.block || (row.block==anchor.block && row.cell<anchor.cell))lo=mid+1;
        else hi=mid;
    }
    if(lo && positions[lo-1].block==anchor.block &&
       (lo==count || positions[lo].block!=anchor.block || positions[lo].cell!=anchor.cell))return lo-1;
    return lo<count?lo:count?count-1:0;
}
manual_output_result manual_pager(user_buffer *text,uint64_t handle,uint64_t columns,uint64_t rows,const gultall_seat_info *info,const char *name,const char *hints,manual_pager_layout *layout) {
    manual_output_result result={false,MAN_UNCHANGED};
    user_buffer index={0},report={0},ignored={0};
    seat_paste paste={0};
    keyboard_keys keys={0};uint64_t sequence=0,time=0,used=0,top=0;
    const char *error="insufficient memory\n";
    uint64_t count=0;
    markdown_position anchor={0};
    if(!index_rows(text,&index,&count) ||
       info->capacity>UINT64_MAX/sizeof(gultall_input_event) ||
       !user_grow(&report,info->capacity*sizeof(gultall_input_event)))goto done;
    error="input initialization failed\n";
    if(gultall_console_isolate_input(handle)<0)goto done;
    int64_t initial=snapshot(handle,&keys,&sequence,&time,&ignored);
    if(initial){if(initial==-12)error="insufficient memory\n";goto done;}
    error="output failed\n";
    result.restoration=MAN_RESTORE_FAILED; // Dirty before even partial recovery.
    if(!manual_direct("\x18\x1b[0m\x1b[?25h"))goto done;
    for(;;) {
        if(layout) {
            int64_t new_columns=gultall_console_control(1),new_rows=gultall_console_control(2);
            if(new_columns>0 && new_rows>0 && ((uint64_t)new_columns!=columns || (uint64_t)new_rows!=rows)) {
                rows=(uint64_t)new_rows;
                if((uint64_t)new_columns!=columns) {
                    user_buffer reflowed={0},reindexed={0};
                    markdown_rows positions={0};
                    columns=(uint64_t)new_columns;
                    if(!layout->render(layout->context,columns,&reflowed,&positions) ||
                       !index_rows(&reflowed,&reindexed,&count)) {
                        user_free(&positions.positions);user_free(&reindexed);user_free(&reflowed);
                        error="insufficient memory during resize\n";goto done;
                    }
                    user_free(text);user_free(&index);user_free(&layout->rows.positions);
                    *text=reflowed;index=reindexed;layout->rows=positions;
                }
                top=find_position((const void*)layout->rows.positions.data,count,anchor);
                uint64_t limit=page_limit(count,rows);
                if(top>limit)top=limit;
            }
        }
        if(!paint(text,(void*)index.data,count,top,columns,rows,name,hints))goto done;
        for(;;) {
            gultall_input_event event;
            gultall_fs_io_desc io={56,1,0,handle,(uint64_t)&event,sizeof event,0};
            int64_t r=gultall_fs_read((uint64_t)&io);
            if(r==-75)goto lost;
            error="input read failed\n";
            if(r==-11)continue;
            if(r!=sizeof event)goto done;
            if(event.type==GULTALL_EV_PASTE) {
                if(used || !seat_paste_record(&paste,&event,&sequence,&time))goto lost;
                continue;
            }
            if(paste.active)goto lost;
            if(used>=info->capacity)goto lost;
            ((gultall_input_event*)report.data)[used++]=event;
            if(event.type || event.code)continue;
            gultall_input_event *events=(void*)report.data;
            if(!valid_report(events,used,&keys,sequence,time))goto lost;
            uint64_t next=top,limit=page_limit(count,rows);
            for(uint64_t i=0;i+1<used;i++) {
                unsigned key=action(&events[i],&keys,&ignored);
                if(key=='q'){result.operation_ok=true;error=0;goto done;}
                uint64_t step=(key==' '||key==109||key==104)?rows-1:1;
                if(rows>1) {
                    if(key==' '||key==109||key==108)next=step>limit-next?limit:next+step;
                    if(key==104||key==103)next=step>next?0:next-step;
                }
            }
            bool check_geometry=layout && used==1;
            sequence=event.sequence;time=event.time_ns;used=0;
            if(next!=top) {
                top=next;
                if(layout)anchor=((const markdown_position*)layout->rows.positions.data)[top];
                break;
            }
            if(check_geometry)break;
            continue;
lost:
            paste.active=false;
            // A loss/membership marker invalidates any partial assembly. SYNC
            // can grow inventory; failure while active still uses checked cleanup.
            used=0;error="input resynchronization failed\n";
            int64_t recovered=snapshot(handle,&keys,&sequence,&time,&ignored);
            if(recovered){if(recovered==-12)error="insufficient memory during input resynchronization\n";goto done;}
            break;
        }
        error="output failed\n";
    }
done:
    if(result.restoration!=MAN_UNCHANGED) {
        // Recover without scrolling: the cursor may still be on the status row.
        // Always attempt every cleanup part, even after one fails. No allocation.
        if(layout) {
            int64_t height=gultall_console_control(2);
            if(height>0)rows=(uint64_t)height;
        }
        bool reset=manual_direct("\x18\x1b[0m\x1b[?25h\r");
        bool placed=position(rows);
        bool cleared=manual_direct("\x1b[2K\r");
        if(reset&&placed&&cleared)result.restoration=MAN_RESTORED;
    }
    if(error)diagnostic(name,error);
    if(result.restoration==MAN_RESTORE_FAILED)diagnostic(name,"terminal restoration failed\n");
    user_free(&ignored);user_free(&report);user_free(&index);user_free(&inventory);user_free(&suppressed);inventory_count=0;
    return result;
}

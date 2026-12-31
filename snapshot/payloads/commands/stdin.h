#ifndef GULTALL_COMMAND_STDIN_H
#define GULTALL_COMMAND_STDIN_H

#include "../seat_keyboard.h"

#ifndef GULTALL_COMMAND_STDIN_HANDLE
#define GULTALL_COMMAND_STDIN_HANDLE 0
#endif

/* The native console supplies seat records. Single-continuation byte tools
 * decode complete reports with the same keyboard policy as the shell/pager.
 * Pipes and files bypass translation. This mode has no line editor or echo. */
static struct {
    user_buffer report;
    keyboard_keys keys;
    uint64_t sequence, time, begin, end;
    bool initialized, console, eof, synchronized;
    seat_paste paste;
    unsigned char encoded[4];
    uint64_t encoded_at, encoded_size;
} command_input;

/* After a successful read, identifies interactive input so a stream filter
 * can publish the bytes before waiting for another key or paste. */
static inline bool command_stdin_uses_console(void) {
    return command_input.console;
}

static uint64_t stdin_encode(unsigned scalar,unsigned char out[4]) {
    if(scalar<0x80) {out[0]=scalar;return 1;}
    unsigned size=scalar<0x800?2:scalar<0x10000?3:4;
    for(unsigned i=size-1;i>0;i--) {
        out[i]=0x80|(scalar&0x3f);
        scalar>>=6;
    }
    out[0]=(size==2?0xc0:size==3?0xe0:0xf0)|scalar;
    return size;
}

static int64_t command_stdin(void *buffer,uint64_t bytes) {
    if(!command_input.initialized) {
        int64_t console=GULTALL_COMMAND_STDIN_HANDLE ? 1 : gultall_stdin_is_console();
        if(console<0)return console;
        command_input.initialized=true;
        command_input.console=console!=0;
    }
    if(!command_input.console)return gultall_stdin_read(buffer,bytes);
    if(!bytes)return 0;

    user_buffer *report=&command_input.report;
    while(command_input.begin==command_input.end &&
          command_input.encoded_at==command_input.encoded_size && !command_input.eof) {
        if(!command_input.synchronized) {
            int64_t result=seat_synchronize(GULTALL_COMMAND_STDIN_HANDLE,&command_input.keys,
                &command_input.sequence,&command_input.time);
            if(result<0)return result;
            command_input.synchronized=true;
        }
        gultall_input_event event;
        gultall_fs_io_desc input = {
            sizeof input, 1, 0, GULTALL_COMMAND_STDIN_HANDLE, (uint64_t)&event, sizeof event, 0,
        };
        int64_t result=GULTALL_COMMAND_STDIN_HANDLE ? gultall_fs_read((uint64_t)&input)
                                                   : gultall_stdin_read(&event,sizeof event);
        if(result==-11)continue;
        if(result==-75) {
            report->length=0;
            command_input.paste.active=false;
            command_input.synchronized=false;
            continue;
        }
        if(result<0)return result;
        if(result!=sizeof event)return -5;
        if(event.type==GULTALL_EV_PASTE) {
            if(report->length || !seat_paste_record(&command_input.paste,&event,
                                                   &command_input.sequence,&command_input.time)) {
                report->length=0;
                command_input.paste.active=false;
                command_input.synchronized=false;
                continue;
            }
            if(event.code==GULTALL_PASTE_SCALAR) {
                command_input.encoded_at=0;
                command_input.encoded_size=stdin_encode(event.value,command_input.encoded);
            }
            continue;
        }
        if(command_input.paste.active) {
            command_input.paste.active=false;
            command_input.synchronized=false;
            continue;
        }
        if(!user_append(report,&event,sizeof event))return -12;
        if(event.type||event.code)continue;
        gultall_input_event *events=(void*)report->data;
        uint64_t count=report->length/sizeof event;
        if(!valid_report(events,count,&command_input.keys,command_input.sequence,command_input.time)) {
            report->length=0;
            command_input.paste.active=false;
            command_input.synchronized=false;
            continue;
        }
        command_input.begin=command_input.end=0;
        for(uint64_t i=0;i+1<count;i++) {
            gultall_input_event *key=&events[i];
            gultall_seat_entry *source=find_source(key->source);
            bool eof=key->type==GULTALL_EV_KEY&&key->code==32&&key->value==1&&
                !(source->flags&GULTALL_SEAT_SOURCE_POINTER)&&
                (key->modifiers&12u)&&!(key->modifiers&240u)&&
                !(source->keys[4]&1u)&&!(seat_suppression(source)[4]&1u);
            unsigned ch=seat_key(&command_input.keys,key);
            if(eof) {
                command_input.eof=true;
                break;
            }
            if(ch) {
                // Compaction never reaches the unread part of the report.
                report->data[command_input.end++]=(unsigned char)ch;
            }
        }
        command_input.sequence=event.sequence;
        command_input.time=event.time_ns;
        report->length=0;
    }
    if(command_input.encoded_at!=command_input.encoded_size) {
        uint64_t n=command_input.encoded_size-command_input.encoded_at;
        if(n>bytes)n=bytes;
        memcpy(buffer,command_input.encoded+command_input.encoded_at,n);
        command_input.encoded_at+=n;
        return n;
    }
    uint64_t n=command_input.end-command_input.begin;
    if(n>bytes)n=bytes;
    if(n)memcpy(buffer,report->data+command_input.begin,n);
    command_input.begin+=n;
    return n;
}

static void command_stdin_close(void) {
    user_free(&command_input.report);
    user_free(&inventory);
    user_free(&suppressed);
}

#endif

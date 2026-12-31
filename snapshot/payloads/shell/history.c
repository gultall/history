#include "history.h"
void history_reset(shell_history *h) {
    user_free(&h->draft);
    h->browsing=false;
    h->position=0;
}
void history_free(shell_history *h) {
    history_reset(h);
    user_free(&h->entries);
    user_free(&h->text);
}
bool history_record(shell_history *h,const unsigned char *line,uint64_t length) {
    history_reset(h);
    bool blank=true;
    for(uint64_t i=0;i<length;i++)if(line[i]!=' ' && line[i]!='\t')blank=false;
    if(blank)return true;
    if(length>UINT64_MAX-h->text.length || sizeof(history_entry)>UINT64_MAX-h->entries.length)return false;
    // Fund both vectors before changing either logical length or publishing an
    // entry. Capacity growth alone is private and does not invalidate offsets.
    if(!user_grow(&h->entries,h->entries.length+sizeof(history_entry)) ||
       !user_grow(&h->text,h->text.length+length))return false;
    history_entry entry={h->text.length,length};
    return user_append(&h->text,line,length) && user_append(&h->entries,&entry,sizeof entry);
}
int history_move(shell_history *h,bool older,user_buffer *line) {
    uint64_t count=h->entries.length/sizeof(history_entry);
    if(!count || (!h->browsing && !older))return 0;
    uint64_t next;
    if(!h->browsing)next=count-1;
    else if(older){if(!h->position)return 0;next=h->position-1;}
    else next=h->position+1;
    user_buffer draft={0};
    if(!h->browsing && !user_append(&draft,line->data,line->length))return -1;
    const unsigned char *source;
    uint64_t length;
    if(next==count){source=h->draft.data;length=h->draft.length;}
    else {
        const history_entry *entry=&((const history_entry*)h->entries.data)[next];
        source=h->text.data+entry->offset;length=entry->length;
    }
    if(!user_grow(line,length)){user_free(&draft);return -1;}
    for(uint64_t i=0;i<length;i++)line->data[i]=source[i];
    line->length=length;
    if(next==count)history_reset(h);
    else {
        if(!h->browsing)h->draft=draft;
        h->browsing=true;h->position=next;
    }
    return 1;
}

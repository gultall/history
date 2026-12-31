#ifndef GULTALL_ENVIRONMENT_H
#define GULTALL_ENVIRONMENT_H
#include "../user_memory.h"
/* Caller owns and synchronizes each instance, including all borrowed entry/value
 * use and spawn. Init with {0}; destroy with clear. Names are counted ASCII
 * identifiers, values counted non-NUL bytes. Errors preserve the old instance.
 * Inputs must remain readable; self-borrowed set inputs are supported. */
typedef struct { uint64_t offset, name, length; } gultall_env_index;
typedef struct { user_buffer storage, index; uint64_t count; } gultall_environment;
static inline bool gultall_env_name(const unsigned char *s,uint64_t n) {
    if(!n)return false;
    for(uint64_t i=0;i<n;i++)if(!((s[i]>='A'&&s[i]<='Z')||(s[i]>='a'&&s[i]<='z')||s[i]=='_'||(i&&s[i]>='0'&&s[i]<='9')))return false;
    return true;
}
static inline void gultall_env_clear(gultall_environment *e) { user_free(&e->storage);user_free(&e->index);e->count=0; }
/* Entry enumeration preserves insertion order; entry.bytes excludes NUL.
 * Borrowed bytes expire on mutation/clear of this instance. */
static inline bool gultall_env_entry(const gultall_environment *e,uint64_t index,gultall_arg *out) {
    if(index>=e->count)return false;
    const unsigned char *p=e->storage.data;
    while(index--)p+=user_strlen((const char*)p)+1;
    *out=(gultall_arg){(uint64_t)p,user_strlen((const char*)p)};return true;
}
static inline uint64_t gultall_env_name_bytes(const unsigned char *p) {uint64_t n=0;while(p[n]!='=')n++;return n;}
static inline bool gultall_env_matches(const unsigned char *p,const void *name,uint64_t n) {
    const unsigned char *s=name;
    for(uint64_t i=0;i<n;i++)if(!p[i]||p[i]=='='||p[i]!=s[i])return false;
    return p[n]=='=';
}
#ifndef GULTALL_ENV_COMPARE
#define GULTALL_ENV_COMPARE() ((void)0)
#endif
static inline int gultall_env_compare(const unsigned char *a,uint64_t an,const unsigned char *b,uint64_t bn) {
    GULTALL_ENV_COMPARE();
    for(uint64_t i=0;i<an&&i<bn;i++) {
        if(a[i]!=b[i])return a[i]<b[i]?-1:1;
    }
    return (an>bn)-(an<bn);
}
/* 1 present (including empty value), 0 absent, negative EINVAL for invalid name.
 * Binary search compares names only and requires no allocation. */
static inline int64_t gultall_env_get(const gultall_environment *e,const void *name,uint64_t n,gultall_arg *value) {
    if(!gultall_env_name(name,n))return -22;
    const gultall_env_index *index=(const void*)e->index.data;
    uint64_t left=0,right=e->count;
    while(left<right) {
        uint64_t mid=left+(right-left)/2;
        gultall_env_index entry=index[mid];
        const unsigned char *p=e->storage.data+entry.offset;
        int order=gultall_env_compare(p,entry.name,name,n);
        if(order<0)left=mid+1;
        else if(order>0)right=mid;
        else {
            *value=(gultall_arg){(uint64_t)(p+n+1),entry.length-n-1};
            return 1;
        }
    }
    *value=(gultall_arg){0};
    return 0;
}
static inline int64_t gultall_env_append(gultall_environment *e,const void *name,uint64_t n,const void *value,uint64_t bytes) {
    if(bytes>UINT64_MAX-2 || n>UINT64_MAX-bytes-2 ||
       e->storage.length>UINT64_MAX-n-bytes-2 ||
       e->index.length>UINT64_MAX-sizeof(gultall_env_index))return -22;
    gultall_env_index entry={e->storage.length,n,n+1+bytes};
    if(!user_append(&e->storage,name,n)||!user_append(&e->storage,"=",1)||
       !user_append(&e->storage,value,bytes)||!user_append(&e->storage,"",1)||
       !user_append(&e->index,&entry,sizeof entry))return -12;
    e->count++;
    return 0;
}
static inline int gultall_env_index_order(const unsigned char *storage,gultall_env_index a,gultall_env_index b) {
    return gultall_env_compare(storage+a.offset,a.name,storage+b.offset,b.name);
}
static inline void gultall_env_sift(const unsigned char *storage,gultall_env_index *index,uint64_t root,uint64_t count) {
    gultall_env_index entry=index[root];
    while(root<count/2) {
        uint64_t child=root*2+1;
        if(child+1<count&&gultall_env_index_order(storage,index[child],index[child+1])<0)child++;
        if(gultall_env_index_order(storage,entry,index[child])>=0)break;
        index[root]=index[child];
        root=child;
    }
    index[root]=entry;
}
/* Sort only the offsets in bounded O(N log N) comparisons. Stored bytes and
 * enumeration order are unaffected. Adjacent equal names reject the import. */
static inline int64_t gultall_env_commit(gultall_environment *e,gultall_environment *fresh) {
    gultall_env_index *index=(void*)fresh->index.data;
    const unsigned char *storage=fresh->storage.data;
    for(uint64_t i=fresh->count/2;i>0;i--)gultall_env_sift(storage,index,i-1,fresh->count);
    for(uint64_t i=fresh->count;i>1;i--) {
        gultall_env_index top=index[0];
        index[0]=index[i-1];
        index[i-1]=top;
        gultall_env_sift(storage,index,0,i-1);
    }
    for(uint64_t i=1;i<fresh->count;i++) {
        if(!gultall_env_index_order(storage,index[i-1],index[i])) {
            gultall_env_clear(fresh);
            return -22;
        }
    }
    gultall_env_clear(e);
    *e=*fresh;
    return 0;
}
static inline int64_t gultall_env_update(gultall_environment *e,const void *name,uint64_t n,const void *value,uint64_t bytes,bool remove) {
    if(!gultall_env_name(name,n)||bytes>UINT64_MAX-2||n>UINT64_MAX-bytes-2)return -22;
    const unsigned char *v=value;
    for(uint64_t i=0;i<bytes;i++)if(!v[i])return -22;
    if(remove) {
        gultall_arg ignored;
        int64_t present=gultall_env_get(e,name,n,&ignored);
        if(present<=0)return present;
    }
    gultall_environment fresh={0};
    int64_t error=0;
    bool found=false;
    const unsigned char *p=e->storage.data;
    for(uint64_t i=0;i<e->count;i++) {
        uint64_t len=user_strlen((const char*)p);
        if(gultall_env_matches(p,name,n)) {
            found=true;
            if(!remove)error=gultall_env_append(&fresh,name,n,value,bytes);
        } else {
            uint64_t split=gultall_env_name_bytes(p);
            error=gultall_env_append(&fresh,p,split,p+split+1,len-split-1);
        }
        if(error)break;
        p+=len+1;
    }
    if(!error&&!found&&!remove)error=gultall_env_append(&fresh,name,n,value,bytes);
    if(!error)return gultall_env_commit(e,&fresh);
    gultall_env_clear(&fresh);
    return error;
}
static inline int64_t gultall_env_set(gultall_environment *e,const void *name,uint64_t n,const void *value,uint64_t bytes) {return gultall_env_update(e,name,n,value,bytes,false);}
static inline int64_t gultall_env_remove(gultall_environment *e,const void *name,uint64_t n) {return gultall_env_update(e,name,n,0,0,true);}
static inline int64_t gultall_env_clone(gultall_environment *e,const gultall_environment *source) {
    gultall_environment fresh={0};
    if(!user_append(&fresh.storage,source->storage.data,source->storage.length)||
       !user_append(&fresh.index,source->index.data,source->index.length)) {
        gultall_env_clear(&fresh);
        return -12;
    }
    fresh.count=source->count;
    gultall_env_clear(e);
    *e=fresh;
    return 0;
}
/* Counted and startup inputs are borrowed through return. Private construction
 * copies each entry once, plus amortized linear geometric buffer growth. */
static inline int64_t gultall_env_build(gultall_environment *e,const gultall_arg *entries,const char *const *strings,uint64_t count) {
    gultall_environment fresh={0};
    int64_t error=0;
    for(uint64_t i=0;i<count;i++) {
        const unsigned char *p=entries?(const void*)entries[i].address:(const void*)strings[i];
        uint64_t len=entries?entries[i].bytes:user_strlen(strings[i]),n=0;
        while(n<len&&p[n]!='=')n++;
        if(n==len||!gultall_env_name(p,n)){error=-22;break;}
        for(uint64_t j=n+1;j<len;j++) {
            if(!p[j]){error=-22;break;}
        }
        if(error)break;
        error=gultall_env_append(&fresh,p,n,p+n+1,len-n-1);
        if(error)break;
    }
    if(!error)return gultall_env_commit(e,&fresh);
    gultall_env_clear(&fresh);
    return error;
}
static inline int64_t gultall_env_import(gultall_environment *e,const gultall_arg *entries,uint64_t count) {
    if(count>UINT64_MAX/sizeof(gultall_arg)||(count&&!entries))return -22;
    return gultall_env_build(e,entries,0,count);
}
static inline int64_t gultall_env_from_startup(gultall_environment *e,const gultall_startup *s) {
    if(!gultall_startup_valid(s))return -22;
    return gultall_env_build(e,0,gultall_environment_strings(s),gultall_environment_count(s));
}
/* Pack descriptors borrowing the instance's immutable entries. The caller
 * owns the initially empty buffer and frees it, including a partial result. */
static inline bool gultall_env_spawn_args(const gultall_environment *e,user_buffer *entries) {
    const unsigned char *p=e->storage.data;
    for(uint64_t i=0;i<e->count;i++) {
        uint64_t len=user_strlen((const char*)p);gultall_arg a={(uint64_t)p,len};
        if(!user_append(entries,&a,sizeof a))return false;
        p+=len+1;
    }
    return true;
}
/* Use the current instance or a separately constructed replacement, including
 * an empty instance. Null is EINVAL. Grant ordering and rights follow the
 * native spawn contract. Inputs and instance are borrowed through return. */
static inline int64_t gultall_env_spawn_plan(bool foreground,uint64_t authority,uint64_t profile,const gultall_environment *e,const void *path,uint64_t path_bytes,const gultall_arg *args,uint64_t argc,const gultall_attachment *grants,uint64_t grant_count) {
    if(!e)return -22;
    user_buffer entries={0};
    if(!gultall_env_spawn_args(e,&entries)){user_free(&entries);return -12;}
    int64_t console=gultall_console_default();
    if(console<0){user_free(&entries);return console;}
    user_buffer delegated={0};
    if(!foreground) {
        gultall_attachment output={(uint64_t)console,1|4|8};
        if(!user_append(&delegated,grants,grant_count*sizeof(*grants))||!user_append(&delegated,&output,sizeof output)){user_free(&delegated);user_free(&entries);return -12;}
    }
    gultall_spawn_console_desc d={{128,3,0,(uint64_t)path,path_bytes,(uint64_t)args,argc,foreground?(uint64_t)grants:(uint64_t)delegated.data,grant_count+(foreground?0:1),(uint64_t)entries.data,e->count},foreground?(uint64_t)console:0,foreground?63:0,foreground?UINT64_MAX:grant_count+1,authority,profile};
    int64_t result=gultall_process_spawn((uint64_t)&d);user_free(&delegated);user_free(&entries);return result;
}
static inline int64_t gultall_env_spawn_mode(bool foreground,const gultall_environment *e,const void *path,uint64_t path_bytes,const gultall_arg *args,uint64_t argc,const gultall_attachment *grants,uint64_t grant_count) {
    return gultall_env_spawn_plan(foreground,0,0,e,path,path_bytes,args,argc,grants,grant_count);
}
static inline int64_t gultall_env_spawn(const gultall_environment *e,const void *path,uint64_t path_bytes,const gultall_arg *args,uint64_t argc,const gultall_attachment *grants,uint64_t grant_count) {
    int64_t source=gultall_console_default();if(source<0)return source;
    bool foreground=gultall_console_session(5,source,0,0)==1;
    return gultall_env_spawn_mode(foreground,e,path,path_bytes,args,argc,grants,grant_count);
}
#endif

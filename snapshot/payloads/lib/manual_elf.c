#include "manual_elf.h"
static uint64_t le(const unsigned char *p,unsigned n) {uint64_t v=0;for(unsigned i=0;i<n;i++)v|=(uint64_t)p[i]<<(8*i);return v;}
static bool extent(uint64_t at,uint64_t n,uint64_t size) {return at<=size&&n<=size-at;}
static bool overlap(uint64_t a,uint64_t n,uint64_t b,uint64_t m) {return n&&m&&a<b+m&&b<a+n;}
static int64_t exact(manual_read_at read,void *context,void *buffer,uint64_t n,uint64_t at) {
    unsigned char *p=buffer;uint64_t done=0;
    while(done<n) {
        int64_t r=read(context,p+done,n-done,at+done);
        if(r<0)return r;if(!r||(uint64_t)r>n-done)return -8;done+=r;
    }return 0;
}
int64_t manual_elf(manual_read_at read,void *context,uint64_t size,user_buffer *bundle,bool *recognized) {
    unsigned char header[64],section[64];*recognized=false;
    if(size<64)return -8;
    int64_t result=exact(read,context,header,64,0);if(result<0)return result;
    if(header[0]!=127||header[1]!='E'||header[2]!='L'||header[3]!='F'||header[4]!=2||header[5]!=1||header[6]!=1||(le(header+16,2)!=2&&le(header+16,2)!=3)||le(header+18,2)!=62||le(header+20,4)!=1||le(header+52,2)!=64)return -8;
    *recognized=true;
    uint64_t table=le(header+40,8),stride=le(header+58,2),count=le(header+60,2),names=le(header+62,2);
    uint64_t ph=le(header+32,8),phsize=le(header+54,2),phcount=le(header+56,2);
    if(phcount!=0xffff&&phcount&&(phsize!=56||!extent(ph,phcount*phsize,size)))return -8;
    if(!table)return (!count&&!names&&phcount!=0xffff)?0:-8;
    if(stride!=64||!extent(table,64,size))return -8;
    result=exact(read,context,section,64,table);if(result<0)return result;
    if(le(section+4,4)!=0)return -8;
    if(!count)count=le(section+32,8);
    if(names==0xffff)names=le(section+40,4);
    if(phcount==0xffff)phcount=le(section+44,4);
    if(phcount&&(phsize!=56||phcount>UINT64_MAX/phsize||!extent(ph,phcount*phsize,size)))return -8;
    if(!count||count>UINT64_MAX/64||!extent(table,count*64,size)||!names||names>=count)return -8;
    result=exact(read,context,section,64,table+names*64);if(result<0)return result;
    uint64_t name_at=le(section+24,8),name_bytes=le(section+32,8);
    if(le(section+4,4)!=3||!name_bytes||!extent(name_at,name_bytes,size))return -8;
    user_buffer strings={0};
    if(!user_grow(&strings,name_bytes)){result=-12;goto done;}
    result=exact(read,context,strings.data,name_bytes,name_at);if(result<0)goto done;
    if(strings.data[0]!=0){result=-8;goto done;}
    bool found=false;uint64_t metadata_at=0,metadata_bytes=0;
    for(uint64_t i=0;i<count;i++) {
        result=exact(read,context,section,64,table+i*64);if(result<0)goto done;
        uint64_t name=le(section,4),at=le(section+24,8),n=le(section+32,8),type=le(section+4,4);
        if(name>=name_bytes){result=-8;goto done;}
        uint64_t end=name;while(end<name_bytes&&strings.data[end])end++;
        if(end==name_bytes){result=-8;goto done;}
        if(i&&type!=8&&!extent(at,n,size)){result=-8;goto done;}
        if(!user_equal((char*)strings.data+name,".gultall.command"))continue;
        if(found||type!=1||le(section+8,8)!=0||le(section+48,8)!=1||!extent(at,n,size)||overlap(at,n,table,count*64)||overlap(at,n,name_at,name_bytes)){result=-8;goto done;}
        found=true;metadata_at=at;metadata_bytes=n;
    }
    if(!found){result=0;goto done;}
    for(uint64_t i=0;i<phcount;i++) {
        unsigned char program[56];result=exact(read,context,program,56,ph+i*56);if(result<0)goto done;
        if(le(program,4)==1) {
            uint64_t at=le(program+8,8),n=le(program+32,8);
            if(!extent(at,n,size)||n>le(program+40,8)||overlap(metadata_at,metadata_bytes,at,n)){result=-8;goto done;}
        }
    }
    if(metadata_bytes==UINT64_MAX||!user_grow(bundle,metadata_bytes+1)){result=-12;goto done;}
    result=exact(read,context,bundle->data,metadata_bytes,metadata_at);if(result<0)goto done;
    bundle->length=metadata_bytes;bundle->data[metadata_bytes]=0;result=1;
    done:user_free(&strings);return result;
}

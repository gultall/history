/* SPDX-License-Identifier: Apache-2.0 */
#ifndef PINGU_JOB_IO_H
#define PINGU_JOB_IO_H
#include "../pingu_stream.h"
#include "output.h"
static uint64_t input_handle,error_handle,root_handle,cwd_handle;
static unsigned input_file;
static unsigned read_bytes(unsigned char *bytes,unsigned length) {
    if(input_file) {
        if(rpc(PINGU_M04_COMMAND_READ,input_handle,0,length,0,0,0,0,0))finish(94);
        unsigned count=(unsigned)output.head.arg[2];
        for(unsigned i=0;i<count;i++)bytes[i]=output.bytes[i];
        return count;
    }
    for(;;) {
        struct pingu_stream_progress p=pingu_stream_read(&stream_work,input_handle,bytes,length);
        if(p.status && p.status!=PINGU_STATUS_WOULD_BLOCK)finish(p.status);
        if(p.bytes || p.eof)return (unsigned)p.bytes;
        wait_io(input_handle,1|4);
    }
}
static uint64_t resolve(const char *path,uint64_t rights) {
    unsigned length=0;while(path[length])length++;
    if(rpc(PINGU_M04_COMMAND_RESOLVE,root_handle,cwd_handle,length,rights,1,0,path,length))finish(95);
    return output.head.arg[1];
}
static uint64_t create(const char *name,int directory) {
    unsigned length=0;while(name[length]){if(name[length]=='/')finish(96);length++;}
    uint64_t status=rpc(PINGU_M04_COMMAND_CREATE,cwd_handle,length,directory?0770:0660,0007,directory?504:11,(uint64_t)directory,name,length);
    if(status)finish(status);
    uint64_t file=output.head.arg[1];
    if(directory) {
        if(rpc(PINGU_M04_COMMAND_ACL,file,0,104,0,0,0,0,0))finish(116);
        unsigned char acl[168]={0};
        for(unsigned i=0;i<104;i++)acl[i]=output.bytes[i];
        uint64_t revision=0;for(unsigned i=0;i<8;i++)revision|=(uint64_t)acl[32+i]<<(8*i);
        acl[6]=1;acl[8]=168;acl[14]=1;
        for(unsigned i=0;i<8;i++)acl[32+i]=(unsigned char)((revision+1)>>(8*i));
        acl[104]=255;acl[105]=1; /* Creation owner allow=511. */
        acl[136]=4;acl[152]=255;acl[153]=1; /* Private bootstrap tag4. */
        if(rpc(PINGU_M04_COMMAND_SET_ACL,file,revision,168,0,0,0,acl,168))finish(117);
    }
    return file;
}
static void close_handle(uint64_t handle) {
    struct pingu_record result;
    if(basic(PINGU_CLOSE,handle,0,0,&result))finish(97);
}
static int equal(const char *a,const char *b) {
    unsigned i=0;while(a[i] && a[i]==b[i])i++;
    return a[i]==b[i];
}
#endif

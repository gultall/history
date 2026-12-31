/* SPDX-License-Identifier: Apache-2.0 */
#ifndef PINGU_UTILITIES_H
#define PINGU_UTILITIES_H
static unsigned char buffer[4096];
#include "memory_test.h"
#include "handle_test.h"
#include "object_test.h"
#include "task_test.h"
static _Noreturn void utility(char **argv,unsigned count) {
    const char *command=argv[0];
    if(equal(command,"tasktest")) {
        task_test(argv,count);
    } else if(equal(command,"objecttest")) {
        object_test(argv,count);
    } else if(equal(command,"handletest")) {
        handle_test(argv,count);
    } else if(equal(command,"memtest")) {
        memory_test(argv,count);
    } else if(equal(command,"echo")) {
        for(unsigned i=1;i<count;i++){if(i>1)text(" ");text(argv[i]);}
        text("\n");
    } else if(equal(command,"true")) {
        if(count!=1)finish(1);
    } else if(equal(command,"false")) {
        finish(1);
    } else if(equal(command,"wait")) {
        if(count!=1)finish(1);
        wait_io(stop_handle,8);finish(125);
    } else if(equal(command,"cat") || equal(command,"upper") || equal(command,"wc")) {
        if(count>2 || (count==2 && !equal(command,"cat")))finish(1);
        if(count==2){input_handle=resolve(argv[1],1);input_file=1;}
        uint64_t total=0;
        for(;;) {
            unsigned length=read_bytes(buffer,sizeof(buffer));if(!length)break;
            total+=length;
            if(equal(command,"upper"))for(unsigned i=0;i<length;i++)if(buffer[i]>='a'&&buffer[i]<='z')buffer[i]-=32;
            if(!equal(command,"wc"))write_bytes(output_handle,buffer,length,(int)output_file);
        }
        if(equal(command,"wc")){number(total);text("\n");}
    } else if(equal(command,"write")) {
        if(count!=3)finish(1);
        uint64_t file=create(argv[1],0);
        unsigned length=0;while(argv[2][length])length++;
        if(rpc(PINGU_M04_COMMAND_WRITE,file,0,length,1,0,0,argv[2],length))finish(98);
        if(rpc(PINGU_M04_COMMAND_SYNC,file,0,0,0,0,0,0,0))finish(99);
        close_handle(file);
    } else if(equal(command,"chmod")) {
        /* Deliberately narrow current shell profile: change only owner execute,
           preserving every other ACL tier, tag and creation policy. */
        if(count!=3 || (!equal(argv[1],"u+x") && !equal(argv[1],"u-x")))finish(1);
        uint64_t file=resolve(argv[2],8|256);
        uint64_t status=rpc(PINGU_M04_COMMAND_ACL,file,0,104,0,0,0,0,0);
        if(status)finish(status);
        uint64_t revision=0;for(unsigned b=0;b<8;b++)revision|=(uint64_t)output.bytes[32+b]<<(8*b);
        status=rpc(PINGU_M04_COMMAND_OWNER_EXECUTE,file,revision,(uint64_t)equal(argv[1],"u+x"),0,0,0,0,0);
        if(status)finish(status);
        if(rpc(PINGU_M04_COMMAND_SYNC,file,0,0,0,0,0,0,0))finish(106);
        close_handle(file);
    } else if(equal(command,"mkdir")) {
        if(count!=2)finish(1);
        close_handle(create(argv[1],1));
    } else if(equal(command,"ls")) {
        if(count>2)finish(1);
        uint64_t directory=count==2?resolve(argv[1],32):cwd_handle,cursor=0;
        for(;;) {
            if(rpc(PINGU_M04_COMMAND_ENUMERATE,directory,cursor,0,0,0,0,0,0))finish(100);
            if(!output.head.arg[6])break;
            unsigned length=(unsigned)output.head.arg[2];cursor=output.head.arg[3];
            for(unsigned i=0;i<length;i++)buffer[i]=output.bytes[i];
            write_bytes(output_handle,buffer,length,(int)output_file);text("\n");
        }
        if(count==2)close_handle(directory);
    } else if(equal(command,"rm")) {
        if(count!=2)finish(1);
        unsigned length=0;while(argv[1][length]){if(argv[1][length]=='/')finish(1);length++;}
        if(rpc(PINGU_M04_COMMAND_UNLINK,cwd_handle,length,0,0,0,0,argv[1],length))finish(101);
    } else if(equal(command,"mv")) {
        if(count!=3)finish(1);
        unsigned a=0,b=0;
        while(argv[1][a]){if(argv[1][a]=='/')finish(1);buffer[a]=(unsigned char)argv[1][a];a++;}
        while(argv[2][b]){if(argv[2][b]=='/')finish(1);buffer[a+b]=(unsigned char)argv[2][b];b++;}
        if(rpc(PINGU_M04_COMMAND_RENAME,cwd_handle,cwd_handle,a,b,0,0,buffer,a+b))finish(102);
    } else if(equal(command,"cp")) {
        if(count!=3)finish(1);
        uint64_t source=resolve(argv[1],1),destination=create(argv[2],0);
        uint64_t offset=0;
        for(;;) {
            if(rpc(PINGU_M04_COMMAND_READ,source,offset,sizeof(buffer),1,0,0,0,0))finish(103);
            unsigned length=(unsigned)output.head.arg[2];if(!length)break;
            for(unsigned i=0;i<length;i++)buffer[i]=output.bytes[i];
            if(rpc(PINGU_M04_COMMAND_WRITE,destination,offset,length,1,0,0,buffer,length))finish(104);
            offset+=length;
        }
        if(rpc(PINGU_M04_COMMAND_SYNC,destination,0,0,0,0,0,0,0))finish(105);
        close_handle(source);close_handle(destination);
    } else if(equal(command,"env")) {
        if(!environment_count)text("M05 native command profile: no ambient environment\n");
        for(unsigned i=0;i<environment_count;i++){text(environment[i]);text("\n");}
    } else {
        write_bytes(error_handle,"unsupported utility\n",20,0);finish(5);
    }
    if(output_file && rpc(PINGU_M04_COMMAND_SYNC,output_handle,0,0,0,0,0,0,0))finish(106);
    finish(0);
}
#endif

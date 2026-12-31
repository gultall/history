/* SPDX-License-Identifier: Apache-2.0 */
#include "private.h"
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>
struct pingu_file_descriptor pingu_fds[16];
uint64_t pingu_root, pingu_cwd, pingu_stop, pingu_discovery;
static struct pingu_stream_workspace streams __attribute__((aligned(4096)));
static struct pingu_file_descriptor *descriptor(int fd) {
    if (fd<0 || fd>=16 || !pingu_fds[fd].handle) { errno=EBADF; return NULL; }
    return &pingu_fds[fd];
}
static int information(struct pingu_file_descriptor *fd, struct stat *out) {
    memset(out,0,sizeof(*out));
    if (fd->file) {
        long status=pingu_rpc(PINGU_M04_COMMAND_INFO,fd->handle,0,0,0,0,NULL,0);
        if (status) return pingu_error(status);
        if (pingu_reply.head.arg[4]>INT64_MAX) { errno=EOVERFLOW; return -1; }
        out->st_ino=(ino_t)pingu_reply.head.arg[2];
        out->st_size=(off_t)pingu_reply.head.arg[4];
        /* Type only; no invented Unix ACL/ownership result. Native rights
           were captured on acquisition and remain authoritative. */
        out->st_mode=pingu_reply.head.arg[5] ? S_IFDIR : S_IFREG;
    } else {
        struct pingu_record result;
        long status=pingu_retry(PINGU_STREAM_QUERY,fd->handle,0,0,&result);
        if (status) return pingu_error(status);
        out->st_mode=result.arg[4]>=2 ? S_IFCHR : S_IFIFO;
    }
    out->st_blksize=4096;
    return 0;
}
int fstat(int number, struct stat *out) {
    struct pingu_file_descriptor *fd=descriptor(number);
    if (!fd) return -1;
    if (!out) { errno=EFAULT; return -1; }
    return information(fd,out);
}
int isatty(int number) {
    struct stat st;
    if (fstat(number,&st)) return 0;
    if (S_ISCHR(st.st_mode)) return 1;
    errno=ENOTTY;
    return 0;
}
int open(const char *path,int flags,...) {
    if (flags!=O_RDONLY) { errno=ENOTSUP; return -1; }
    size_t length=strnlen(path,513);
    if (!length) { errno=ENOENT; return -1; }
    if (length>512) { errno=ENAMETOOLONG; return -1; }
    unsigned number;
    for (number=3;number<16 && pingu_fds[number].handle;number++) {}
    if (number==16) { errno=EMFILE; return -1; }
    /* READ|QUERY; confined by the kernel to the captured root/cwd. */
    long status=pingu_rpc(PINGU_M04_COMMAND_RESOLVE,pingu_root,pingu_cwd,length,9,1,path,length);
    if (status) return pingu_error(status);
    pingu_fds[number]=(struct pingu_file_descriptor){.handle=pingu_reply.head.arg[1],.file=1,.readable=1};
    return (int)number;
}
int close(int number) {
    struct pingu_file_descriptor *fd=descriptor(number);
    if (!fd) return -1;
    if (fd->file && fd->writable) {
        long status=pingu_rpc(PINGU_M04_COMMAND_SYNC,fd->handle,0,0,0,0,NULL,0);
        if (status) return pingu_error(status);
    }
    struct pingu_record result;
    long status=pingu_retry(PINGU_CLOSE,fd->handle,0,0,&result);
    if (status) return pingu_error(status);
    *fd=(struct pingu_file_descriptor){0};
    return 0;
}
int read(int number,void *bytes,size_t length) {
    struct pingu_file_descriptor *fd=descriptor(number);
    if (!fd) return -1;
    if (!fd->readable) { errno=EBADF; return -1; }
    if (!length) return 0;
    if (length>4096) length=4096;
    pingu_check_stop();
    if (fd->file) {
        /* Positioned I/O gives the process-private descriptor its own cursor. */
        long status=pingu_rpc(PINGU_M04_COMMAND_READ,fd->handle,fd->position,length,1,0,NULL,0);
        if (status) return pingu_error(status);
        size_t count=(size_t)pingu_reply.head.arg[2];
        if (count>length || fd->position>UINT64_MAX-count) return pingu_error(PINGU_STATUS_UNRECOVERABLE);
        memcpy(bytes,pingu_reply.data,count);
        fd->position+=count;
        return (int)count;
    }
    for (;;) {
        struct pingu_stream_progress result=pingu_stream_read(&streams,fd->handle,bytes,length);
        if (result.status && result.status!=PINGU_STATUS_WOULD_BLOCK) return pingu_error((long)result.status);
        if (result.bytes || result.eof) return (int)result.bytes;
        if (pingu_wait(fd->handle,1|4)) return -1;
    }
}
int write(int number,const void *bytes,size_t length) {
    struct pingu_file_descriptor *fd=descriptor(number);
    if (!fd) return -1;
    if (!fd->writable) { errno=EBADF; return -1; }
    if (!length) return 0;
    if (length>4096) length=4096;
    pingu_check_stop();
    if (fd->file) {
        long status=pingu_rpc(PINGU_M04_COMMAND_WRITE,fd->handle,fd->position,length,1,0,bytes,length);
        if (status) return pingu_error(status);
        size_t count=(size_t)pingu_reply.head.arg[2];
        if (!count || count>length || fd->position>UINT64_MAX-count) return pingu_error(PINGU_STATUS_UNRECOVERABLE);
        fd->position+=count;
        return (int)count;
    }
    for (;;) {
        struct pingu_stream_progress result=pingu_stream_write(&streams,fd->handle,bytes,length);
        if (result.status && result.status!=PINGU_STATUS_WOULD_BLOCK) return pingu_error((long)result.status);
        if (result.bytes) return (int)result.bytes;
        if (pingu_wait(fd->handle,2|4)) return -1;
    }
}
off_t lseek(int number,off_t offset,int whence) {
    struct pingu_file_descriptor *fd=descriptor(number);
    if (!fd) return (off_t)-1;
    if (!fd->file) { errno=ESPIPE; return (off_t)-1; }
    uint64_t base=0;
    if (whence==SEEK_CUR) base=fd->position;
    else if (whence==SEEK_END) {
        struct stat st;
        if (information(fd,&st)) return (off_t)-1;
        base=(uint64_t)st.st_size;
    } else if (whence!=SEEK_SET) { errno=EINVAL; return (off_t)-1; }
    uint64_t magnitude=offset<0 ? (uint64_t)(-(offset+1))+1 : (uint64_t)offset;
    if ((offset<0 && magnitude>base) || (offset>=0 && magnitude>(uint64_t)INT64_MAX-base)) {
        errno=EINVAL; return (off_t)-1;
    }
    fd->position=offset<0 ? base-magnitude : base+magnitude;
    return (off_t)fd->position;
}

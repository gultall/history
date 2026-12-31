// Native entry supplies the startup record in RDI and has no return address.
.section .text.entry,"ax",@progbits
.global _start
.type _start,@function
_start:
    xor %ebp, %ebp
    and $-16, %rsp
    call __gultall_mlibc_bootstrap
    ud2
.size _start, .-_start

// Native thread entry uses the same ABI as process entry.
.global __gultall_mlibc_main_thread
.hidden __gultall_mlibc_main_thread
.type __gultall_mlibc_main_thread,@function
__gultall_mlibc_main_thread:
    xor %ebp, %ebp
    call __gultall_mlibc_enter
    ud2
.size __gultall_mlibc_main_thread, .-__gultall_mlibc_main_thread

// Static atexit and C++ destructor registration use this image identity.
.section .data.rel.local,"aw",@progbits
.balign 8
.global __dso_handle
.hidden __dso_handle
.type __dso_handle,@object
__dso_handle:
    .quad __dso_handle
.size __dso_handle, .-__dso_handle

.section .note.GNU-stack,"",@progbits

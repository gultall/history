.section .text.gultall_pthread_entry,"ax",@progbits
.global __gultall_pthread_entry
.hidden __gultall_pthread_entry
.type __gultall_pthread_entry,@function
__gultall_pthread_entry:
    xor %ebp, %ebp
    mov %rsp, %rsi
    call __gultall_pthread_enter
    ud2
.size __gultall_pthread_entry, .-__gultall_pthread_entry

.section .note.GNU-stack,"",@progbits

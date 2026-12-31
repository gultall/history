.section .text.entry,"ax",@progbits
.global _start
.type _start,@function
_start:
    xor %ebp, %ebp
    mov %rsp, %rdi
    lea main(%rip), %rsi
    call __mlibc_entry@PLT
    ud2
.size _start, .-_start

.section .note.GNU-stack,"",@progbits

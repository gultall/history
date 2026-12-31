/* FreeType's cmap validator jumps within its current userspace continuation.
 * Save RBX, RBP, R12-R15, caller RSP and return RIP in the eight-word record.
 * This integer-only port never changes floating-point control state. */
.text
.globl gultall_ft_setjmp
.type gultall_ft_setjmp,@function
gultall_ft_setjmp:
    mov %rbx, 0(%rdi)
    mov %rbp, 8(%rdi)
    mov %r12, 16(%rdi)
    mov %r13, 24(%rdi)
    mov %r14, 32(%rdi)
    mov %r15, 40(%rdi)
    lea 8(%rsp), %rax
    mov %rax, 48(%rdi)
    mov (%rsp), %rax
    mov %rax, 56(%rdi)
    xor %eax, %eax
    ret
.size gultall_ft_setjmp,.-gultall_ft_setjmp

.globl gultall_ft_longjmp
.type gultall_ft_longjmp,@function
gultall_ft_longjmp:
    mov %esi, %eax
    mov $1, %edx
    test %eax, %eax
    cmovz %edx, %eax
    mov 0(%rdi), %rbx
    mov 8(%rdi), %rbp
    mov 16(%rdi), %r12
    mov 24(%rdi), %r13
    mov 32(%rdi), %r14
    mov 40(%rdi), %r15
    mov 48(%rdi), %rsp
    jmp *56(%rdi)
.size gultall_ft_longjmp,.-gultall_ft_longjmp

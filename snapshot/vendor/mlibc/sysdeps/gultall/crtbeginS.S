.section .data.rel.local,"aw",@progbits
.balign 8
.global __dso_handle
.hidden __dso_handle
.type __dso_handle,@object
__dso_handle:
    .quad __dso_handle
.size __dso_handle, .-__dso_handle

.section .text.gultall_fini,"ax",@progbits
.weak __cxa_finalize
.type .Lgultall_fini,@function
.Lgultall_fini:
    cmpq $0, __cxa_finalize@GOTPCREL(%rip)
    je .Ldone
    lea __dso_handle(%rip), %rdi
    jmp __cxa_finalize@PLT
.Ldone:
    ret
.size .Lgultall_fini, .-.Lgultall_fini

.section .fini_array,"aw",@fini_array
.balign 8
.quad .Lgultall_fini

.section .note.GNU-stack,"",@progbits

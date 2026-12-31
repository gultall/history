// Native APIC startup. The BSP fills the low identity template before any
// SIPI. Its dedicated transition root maps only this page. After PAT and
// long mode are ready, the AP adopts the kernel root and jumps to owned code.
.section .rodata
.global native_ap_start
.global native_ap_end
.global native_ap_arguments
.global native_ap_gdt
.global native_ap_gdt_base
.global native_ap_offset
.global native_ap_long
.code16
native_ap_start:
    cli
    cld
    mov ax, cs
    mov ds, ax
    // lgdt [disp16] with a 32-bit base.
    .byte 0x66, 0x0f, 0x01, 0x16
    .word native_ap_gdtr - native_ap_start
    mov eax, cr4
    or eax, 0x20
    mov cr4, eax
    // mov eax, [moffs16]
    .byte 0x66, 0xa1
    .word native_ap_arguments - native_ap_start
    mov cr3, eax
    mov ecx, 0xc0000080
    rdmsr
    or eax, 0x900
    wrmsr
    mov eax, cr0
    or eax, 0x80010001
    mov cr0, eax
    // Operand-size override for the far m16:32 pointer.
    .byte 0x66, 0xff, 0x2e
    .word native_ap_offset - native_ap_start
.code64
native_ap_long:
    mov ax, 16
    mov ds, ax
    mov es, ax
    mov ss, ax
    xor eax, eax
    mov fs, ax
    mov gs, ax
    lea rbx, [rip + native_ap_arguments]
    mov r10, cr0
    mov rax, r10
    or rax, 0x40000000
    and rax, -536870913
    mov cr0, rax
    wbinvd
    mov r11, cr4
    and r11, -129
    mov cr4, r11
    mov rax, cr3
    mov cr3, rax
    mov ecx, 0x277
    mov eax, {pat_lo}
    mov edx, {pat_hi}
    wrmsr
    wbinvd
    // Set the FPU baseline before running any compiler-generated code.
    mov rax, cr4
    or rax, 0x600
    mov cr4, rax
    and r10, -1610612749
    or r10, 2
    mov rax, [rbx + 8]
    mov rsp, [rbx + 16]
    mov rdi, [rbx + 24]
    mov rdx, [rbx + 32]
    mov cr3, rax
    mov cr0, r10
    xor rbp, rbp
    call rdx
    ud2
.p2align 3
native_ap_arguments:
    .zero 40
native_ap_gdt:
    .quad 0, 0x00af9b000000ffff, 0x00cf93000000ffff
native_ap_gdtr:
    .word 23
native_ap_gdt_base:
    .long 0
native_ap_offset:
    .long 0
    .word 8
native_ap_end:
.text

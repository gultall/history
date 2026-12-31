OUTPUT_FORMAT(elf64-x86-64)
ENTRY(_start)
PHDRS { text PT_LOAD; rodata PT_LOAD; data PT_LOAD; }
SECTIONS {
    . = 0xffffffff80000000;
    _image_start = .;
    . = ALIGN(4096);
    _text_start = .;
    .text : { *(.text .text.*) } :text
    . = ALIGN(4096);
    _text_end = .;
    .rodata : { *(.rodata .rodata.*) } :rodata
    . = ALIGN(4096);
    _ro_end = .;
    .data : { *(.data .data.*) } :data
    .bss : { *(.bss .bss.*) *(COMMON) } :data
    . = ALIGN(4096);
    _image_end = .;
    /DISCARD/ : { *(.eh_frame*) *(.note*) }
}

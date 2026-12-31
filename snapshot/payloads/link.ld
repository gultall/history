ENTRY(_start)
PHDRS {
 text PT_LOAD FLAGS(5);
 rodata PT_LOAD FLAGS(4);
 data PT_LOAD FLAGS(6);
}
SECTIONS {
 . = DEFINED(image_start) ? image_start : 0x400000;
 .text : { *(.text.entry) *(.text .text.*) } :text
 . = ALIGN(4096);
 .rodata : { *(.rodata .rodata.*) } :rodata
 . = ALIGN(4096);
 .data : { *(.data .data.*) } :data
 .bss : { *(.bss .bss.*) *(COMMON) } :data
 .gultall.command 0 : { KEEP(*(.gultall.command)) } :NONE
 .gultall.icon 0 : { KEEP(*(.gultall.icon)) } :NONE
 .gultall.gui 0 : { KEEP(*(.gultall.gui)) } :NONE
 /DISCARD/ : { *(.eh_frame*) *(.comment*) *(.note*) }
}

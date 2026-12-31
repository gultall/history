ENTRY(_start)
PHDRS {
 text PT_LOAD FILEHDR PHDRS FLAGS(5);
 rodata PT_LOAD FLAGS(4);
 data PT_LOAD FLAGS(6);
 tls PT_TLS FLAGS(4);
}
SECTIONS {
 PROVIDE(__gultall_mlibc_stack_bytes = 64 * 1024);
 __ehdr_start = DEFINED(image_start) ? image_start : 0x400000;
 . = __ehdr_start + SIZEOF_HEADERS;
 .text : { *(.text.entry) *(.text .text.*) } :text
 . = ALIGN(4096);
 .rodata : { *(.rodata .rodata.*) } :rodata
 . = ALIGN(4096);
 .preinit_array : {
  PROVIDE_HIDDEN(__preinit_array_start = .);
  KEEP(*(.preinit_array))
  PROVIDE_HIDDEN(__preinit_array_end = .);
 } :data
 .init_array : {
  PROVIDE_HIDDEN(__init_array_start = .);
  KEEP(*(SORT_BY_INIT_PRIORITY(.init_array.*))) KEEP(*(.init_array))
  PROVIDE_HIDDEN(__init_array_end = .);
 } :data
 .fini_array : {
  PROVIDE_HIDDEN(__fini_array_start = .);
  KEEP(*(SORT_BY_INIT_PRIORITY(.fini_array.*))) KEEP(*(.fini_array))
  PROVIDE_HIDDEN(__fini_array_end = .);
 } :data
 /* Keep the variant-II TLS template aligned even with a more-aligned .tbss. */
 .tdata : ALIGN(ALIGNOF(.tbss)) { *(.tdata .tdata.*) } :data :tls
 .tbss : { *(.tbss .tbss.*) } :data :tls
 .data : { *(.data .data.*) } :data
 .bss : { *(.bss .bss.*) *(COMMON) } :data
 .gultall.command 0 : { KEEP(*(.gultall.command)) } :NONE
 /DISCARD/ : { *(.eh_frame*) *(.comment*) *(.note*) }
}

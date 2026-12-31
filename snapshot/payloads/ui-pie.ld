/* Keep named, non-loadable desktop metadata when --gc-sections links a PIE. */
SECTIONS {
    .gultall.command 0 (INFO) : { KEEP(*(.gultall.command)) }
    .gultall.icon 0 (INFO) : { KEEP(*(.gultall.icon)) }
    .gultall.gui 0 (INFO) : { KEEP(*(.gultall.gui)) }
}
INSERT AFTER .bss;

SECTIONS {
  . = 0x18000000;
  .image : { *(.header) *(.text*) *(.rodata*) *(.data*) *(.bss*) *(COMMON) . = ALIGN(4); LONG(0) }
  /DISCARD/ : { *(.ARM*) *(.comment) *(.note*) }
}

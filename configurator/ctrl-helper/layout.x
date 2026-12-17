ENTRY(entry)
SECTIONS {
  . = 0x20018000;
  .vectors : { LONG(0x2001c610) LONG(entry) }
  . = 0x20018040;
  .mailbox : { LONG(0) . = . + 32; }
  .text : { *(.text*) *(.rodata*) }
  .data : { *(.data*) *(.bss*) }
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.comment*) }
}
ASSERT(SIZEOF(.data) == 0, "RAM helper must be stateless")
ASSERT(. <= 0x20019000, "RAM helper overlaps buffer")

/* Offline link test only. Use the first half of the 256 KiB user flash
   for this check, leaving the upper half (including settings) untouched. */
ENTRY(Reset)
MEMORY {
  FLASH (rx) : ORIGIN = 0, LENGTH = 128K
  RAM (rw) : ORIGIN = 0x20000000, LENGTH = 32K
}
SECTIONS {
  .vectors : {
    LONG(ORIGIN(RAM) + LENGTH(RAM))
    LONG(Reset)
    KEEP(*(.vectors))
  } > FLASH
  .text : { *(.text .text.*) *(.rodata .rodata.*) . = ALIGN(4); } > FLASH
  .data : {
    __data = .;
    *(.data .data.*)
    . = ALIGN(4);
    __data_end = .;
  } > RAM AT> FLASH
  __data_load = LOADADDR(.data);
  .bss (NOLOAD) : {
    __bss = .;
    *(.bss .bss.* COMMON)
    . = ALIGN(4);
    __bss_end = .;
  } > RAM
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) }
}
ASSERT(SIZEOF(.vectors) == 192, "SN32F290 needs 16 core vectors and 32 interrupts")
ASSERT(__bss_end <= ORIGIN(RAM) + LENGTH(RAM) - 8192, "less than 8 KiB for stack")

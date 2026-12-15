/* First 16 KiB belong to the Drop bootloader. Last 16 KiB reserved for settings. */
MEMORY {
 FLASH : ORIGIN = 0x4000, LENGTH = 224K
 RAM : ORIGIN = 0x20000000, LENGTH = 128K
}
_stack_start = ORIGIN(RAM) + LENGTH(RAM) - 8;

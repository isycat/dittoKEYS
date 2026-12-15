/* First 16 KiB belong to the Drop bootloader. Last 32 KiB reserved for page log and optional SmartEEPROM. */
MEMORY {
 FLASH : ORIGIN = 0x4000, LENGTH = 208K
 RAM : ORIGIN = 0x20000000, LENGTH = 128K
}
_stack_start = ORIGIN(RAM) + LENGTH(RAM) - 8;

/* SAMD51J18A: 256 KiB flash, 192 KiB RAM. The Drop bootloader owns the first 16 KiB. */
MEMORY
{
  FLASH : ORIGIN = 0x00004000, LENGTH = 256K - 16K
  RAM   : ORIGIN = 0x20000000, LENGTH = 192K
}
_eram = ORIGIN(RAM) + LENGTH(RAM);

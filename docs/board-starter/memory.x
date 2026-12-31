/* The last 8 bytes of RAM carry the bootloader request across a reset. */
MEMORY {
    FLASH : ORIGIN = 0x08000000, LENGTH = 256K
    RAM : ORIGIN = 0x20000000, LENGTH = 40K - 8
}

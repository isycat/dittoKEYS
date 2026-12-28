/* WB32F3G71x9. Reserve the top eight bytes for retained reset data. */
MEMORY {
    FLASH : ORIGIN = 0x08000000, LENGTH = 96K
    RAM : ORIGIN = 0x20000000, LENGTH = 28K - 8
}
ASSERT(ORIGIN(RAM) + LENGTH(RAM) == 0x20006ff8, "Unexpected reset marker address");

/* STM32F303xC uses ROM DFU, with the application at the start of flash.
   Keep the top 8 bytes of regular SRAM out of the stack for a reset request.
   The 8 KiB CCM is separate and unused. */
MEMORY {
    FLASH : ORIGIN = 0x08000000, LENGTH = 256K
    RAM : ORIGIN = 0x20000000, LENGTH = 40K - 8
}
ASSERT(ORIGIN(RAM) + LENGTH(RAM) == 0x20009ff8, "Unexpected reset marker address");

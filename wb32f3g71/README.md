# WB32F3G71

This no_std MCU crate provides GPIO A–C and a polling QSPI master in
eight-bit single-lane mode 0. The optional `build` feature compiles the
matrix, rotary encoder, LED and flash pin declarations from board YAML.
It rejects pin collisions and reserves USB and SWD.

On the MCU, `Hardware::take` requires exclusive ownership of the ports,
selected pins, APB1 clock and reset registers, and QSPI. The application
must set up clocks before use. A port group uses CFGMSK so neighboring
pins keep their settings. Open-drain rows start released. Each QSPI
transfer keeps a single CS active across header and payload. A timeout
releases CS before resetting the peripheral.

Register semantics follow QMK's pinned ChibiOS-Contrib
[WB32F3G71 device header](https://github.com/qmk/ChibiOS-Contrib/blob/77cb0a4f7589f89e724f5e6ecb1d76d514dd1212/os/common/ext/CMSIS/WB32/WB32F3G71xx/wb32f3g71xx.h),
[GPIO](https://github.com/qmk/ChibiOS-Contrib/blob/77cb0a4f7589f89e724f5e6ecb1d76d514dd1212/os/hal/ports/WB32/LLD/GPIOv1/hal_pal_lld.c)
and [SPI](https://github.com/qmk/ChibiOS-Contrib/blob/77cb0a4f7589f89e724f5e6ecb1d76d514dd1212/os/hal/ports/WB32/LLD/SPIv1/hal_spi_lld.c).
The pin flags and divider follow QMK's
[WB32 definitions](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/platforms/chibios/chibios_config.h)
and [SPI implementation](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/platforms/chibios/drivers/spi_master.c).

Run `cargo test --manifest-path wb32f3g71/Cargo.toml --features build`
for YAML checks and register-level simulations. The crate provides no
flash write, erase or USB bootloader commands.

## WB32F3G71x9 startup and USB

The `usb` feature exposes the board startup path on bare metal. It selects
a 12 MHz crystal and PLL / 2 × 12, 72 MHz main clock and 48 MHz USB. The
driver polls the indexed control and interrupt endpoints using byte FIFO
accesses. EP0 has a hardware status stage. The address must be set before
the status handshake. These differ from the STM32F303 peripheral.

The implementation follows QMK's ChibiOS-Contrib
[clock and PHY setup](https://github.com/qmk/ChibiOS-Contrib/blob/77cb0a4f7589f89e724f5e6ecb1d76d514dd1212/os/hal/ports/WB32/WB32F3G71xx/hal_lld.c),
[USB driver](https://github.com/qmk/ChibiOS-Contrib/blob/77cb0a4f7589f89e724f5e6ecb1d76d514dd1212/os/hal/ports/WB32/LLD/USBv1/hal_usb_lld.c)
and [control endpoint definitions](https://github.com/qmk/ChibiOS-Contrib/blob/77cb0a4f7589f89e724f5e6ecb1d76d514dd1212/os/hal/ports/WB32/LLD/USBv1/hal_usb_lld.h).
The [linker reference](https://github.com/qmk/ChibiOS-Contrib/blob/77cb0a4f7589f89e724f5e6ecb1d76d514dd1212/os/common/startup/ARMCMx/compilers/GCC/ld/WB32F3G71x9.ld)
provides 96 KiB flash and 28 KiB SRAM. Keep the final eight bytes of RAM
out of the stack and data sections if using `bootloader`. The request checks
for a software reset and two complementary words before clearing them and
transferring control to the [QMK-selected bootloader address](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/platforms/chibios/mcu_selection.mk).
This is an entry request only. No DFU transfer is implemented here.

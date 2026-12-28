# STM32F303 keyboard GPIO

The default firmware side is a dependency-free `no_std` library. Board crates use
the `build` feature only in their build dependencies to compile the matrix
and encoder groups from YAML. Each group shares one port so a sample is a
single register read. The driver supports GPIO A–C on STM32F303.

The register layout follows [ST's STM32F303xC CMSIS definitions](https://github.com/STMicroelectronics/cmsis-device-f3/blob/master/Include/stm32f303xc.h).
Only the Cortex-M target exposes `Hardware::take`. The caller owns clock
and GPIO initialization and provides the board-specific delay source.
Host tests exercise the same operations on a register map.

The [SPI1 driver](src/spi.rs) uses PA5 for SCK, PA6 for MISO and PA7
for MOSI, all on AF5 as specified by the
[STM32F303xB/C datasheet](https://www.st.com/resource/en/datasheet/stm32f303vc.pdf#page=38).
For boards declaring LED chip selects the generator validates this route
and emits the control pins in YAML order. The driver requires exclusive
access to SPI1 and the APB2 enable and reset registers. The application
must set an appropriate PCLK2 before use. SPI1 runs at PCLK2 / 4.
Each eight-bit write drains the received byte. Status polling is bounded
and any transfer fault releases chip select and resets SPI1.

```powershell
cargo test --locked --manifest-path stm32f303/Cargo.toml --features build
cargo check --locked --manifest-path gmmk-pro-rev1/Cargo.toml --target thumbv7em-none-eabihf --features via
```

## STM32F303xC startup and USB

Enable `usb` for the crystal and PLL startup, cycle counter, USB peripheral
used by the [GMMK Pro rev1 example](../gmmk-pro-rev1/examples/keyboard.rs).
This integration assumes an 8 MHz HSE crystal with no bypass. It selects a
72 MHz core, 36 MHz APB1 and APB2 and a 48 MHz USB clock. Startup checks the
flash latency before switching and stops on a crystal, PLL or clock timeout.
The [QMK clock settings](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/platforms/chibios/boards/GENERIC_STM32_F303XC/configs/mcuconf.h)
and [base board header](https://github.com/qmk/ChibiOS/blob/be44b3305f9a9fe5f2f49a4e7b978db322dc463e/os/hal/boards/ST_STM32F3_DISCOVERY/board.h)
define the frequencies and USB alternate functions. PA12 holds D+ low until
the full-speed peripheral is ready. The [shared HID classes](../gmmk-pro/src/hid.rs) sit above the peripheral.
The [STM32F3 USB definitions](https://github.com/stm32-rs/stm32f3xx-hal/blob/master/src/usb.rs)
specify 512 bytes of spaced packet memory for the xC and an external pull-up.

The ROM request relies on the [rev1 linker memory map](../gmmk-pro-rev1/memory.x).
Reserve the top eight bytes of main SRAM across a software reset and run
`bootloader::enter_if_requested` before configuring clocks or interrupts.
The memory sizes come from the [STM32F303xC linker script](https://github.com/qmk/ChibiOS/blob/be44b3305f9a9fe5f2f49a4e7b978db322dc463e/os/common/startup/ARMCMx/compilers/GCC/ld/STM32F303xC.ld).
The system memory address follows [QMK's target selection](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/platforms/chibios/mcu_selection.mk).
This driver performs no flash erase or programming.

# sn32f290

Allocation-free Rust peripheral drivers for SONiX SN32F290-family parts.
The [SN32F290 reference manual](https://www.sonix.com.tw/webapi/fl219871/SN32F297_V1.8_EN.pdf)
describes the pin multiplexers in section 6.4 and the [pinned CMSIS register definitions](https://github.com/SonixQMK/ChibiOS-Contrib/blob/5bed8690c4434309e3ab3e14348e70e588eb192f/os/common/ext/SONiX/SN32F2xx/SN32F290.h)
identify peripheral addresses. This implementation uses only Rust core.

On bare-metal ARM, acquire the peripheral bank once at reset. This
establishes a 48 MHz clock from the internal oscillator. The SysTick
timer needs polling at least once per millisecond. UART2 uses P1.7/P1.6
for TX/RX at 115200 baud. SPI0 uses P3.0/P3.1/P3.2 and SPI1 uses
P0.12/P1.10/P1.11 for SCK/MISO/MOSI at 24 MHz. The caller must own these
pads and serialize clock, mux and GPIO mode changes. The register backend
for tests is supplied by the caller. The AK820 Pro tests exercise both
peripherals with simulated UART traffic and LCD transactions.

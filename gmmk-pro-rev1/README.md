# GMMK Pro rev1 ANSI

This board crate describes the original STM32F303 ANSI keyboard. It compiles
the switch matrix, key positions, generic keymap, optional VIA layout and
two AW20216S PWM buffers. The knob press is a switch without a key LED.
VIA can change clockwise and counterclockwise bindings independently.
The [input driver](src/input.rs) scans all eleven rows and reads both knob
contacts. It resolves a full turn step through the active layer's current
parent chain. The USB runtime and ROM DFU transport still need integration.
This crate does not yet produce a flashable keyboard image.

The MCU crate compiles the pins from the same board YAML, reserves USB and
SWD, and checks for overlap with SPI and LED pins. The matrix uses open-drain
rows and pulled-up columns. The initial 1 µs settle time is a board tuning
choice. The 30 µs release delay follows [QMK's matrix timing](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/quantum/matrix_common.c).
Aliased pins, adjacent presses, bounce and rotation are covered by host tests.
Timing, diode polarity and direction still need a physical check.

The matrix, LED routing and pin assignments follow the
[rev1 ANSI hardware data](https://github.com/qmk/qmk_firmware/tree/3d4da6de29c8635c9cd232ce456d8fec8d31921b/keyboards/gmmk/pro/rev1/ansi)
and the [shared pin definitions](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/keyboards/gmmk/pro/config.h).
Credit to Glorious and Gigahawk. The owner's VIA file confirms 320F:5044
and the 11 by 8 matrix. The ISO plate needs its own layout. The rev2 uses
a different MCU and bootloader.

Run `cargo test --manifest-path gmmk-pro-rev1/Cargo.toml --features via`.

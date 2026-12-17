# GMMK Pro rev1 ANSI

This board crate describes the original STM32F303 ANSI keyboard. It compiles
the switch matrix, key positions, generic keymap, optional VIA layout and
two AW20216S PWM buffers. The knob press is a switch without a key LED.
VIA can change clockwise and counterclockwise bindings independently.
Physical encoder input, the MCU runtime and a DFU transport still need integration.
This crate does not produce a flashable keyboard image.

The matrix, LED routing and pin assignments follow the
[rev1 ANSI hardware data](https://github.com/qmk/qmk_firmware/tree/3d4da6de29c8635c9cd232ce456d8fec8d31921b/keyboards/gmmk/pro/rev1/ansi)
and the [shared pin definitions](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/keyboards/gmmk/pro/config.h).
Credit to Glorious and Gigahawk. The owner's VIA file confirms 320F:5044
and the 11 by 8 matrix. The ISO plate needs its own layout. The rev2 uses
a different MCU and bootloader.

Run `cargo test --manifest-path gmmk-pro-rev1/Cargo.toml --features via`.

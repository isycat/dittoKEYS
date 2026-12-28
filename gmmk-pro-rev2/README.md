# GMMK Pro rev2

The WestBerry WB32F3G71 revision uses the [shared plate layouts and runtime](../gmmk-pro).
Select ANSI with the default features or ISO with `iso`. Enable `via`
for the protocol, layout export and persistent map interface.

The [QMK rev2 definition](https://github.com/qmk/qmk_firmware/tree/3d4da6de29c8635c9cd232ce456d8fec8d31921b/keyboards/gmmk/pro/rev2)
uses the same 320F:5044 USB identity as rev1 with device version 0.0.2.
Only the WB32 DFU bootloader ID 342D:DFA0 is a candidate for this revision.
The ID is shared by other devices. It cannot establish the plate, model,
flash placement or image compatibility.

Use `input::Inputs::new` with a WB32 port owner and a microsecond delay.
Initialize the two AW20216S chips through `leds::Leds::init` using
`inputs.led_bus()`. External flash shares QSPI with the LED controllers.
Initialization parks flash select PB12 high before starting QSPI, and
frame transfers select only PB13 or PB14. The controller's register and
pin sources are listed in the [MCU documentation](../wb32f3g71).

Run `cargo test --manifest-path gmmk-pro-rev2/Cargo.toml --features iso,via`
from the repository root. The tests use simulated GPIO and QSPI.

The generic [firmware example](examples/keyboard.rs) links for
`thumbv7m-none-eabi` with `--features firmware`. It includes WB32 USB HID,
lock LEDs and the local bootloader gesture. VIA edits stay in RAM. The
[shared matrix runner](../gmmk-pro/README.md) checks both plate choices and
protocol configurations in software. Hardware behavior, physical persistence
and WB32 update transport remain unverified.

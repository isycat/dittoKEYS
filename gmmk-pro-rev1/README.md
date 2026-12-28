# GMMK Pro rev1

This board crate describes the original STM32F303 keyboard.
The default plate is ANSI. Enable `iso` for the ISO plate. It compiles
the switch matrix, key positions, generic keymap, optional VIA layout and
two AW20216S PWM buffers. The knob press is a switch without a key LED.
VIA can change clockwise and counterclockwise bindings independently.
The [input driver](src/input.rs) scans all eleven rows and reads both knob
contacts. It resolves a full turn step through the active layer's current
parent chain. The [runtime](../gmmk-pro/src/runtime.rs) feeds this input to the shared
keyboard engine and queues boot keyboard and consumer reports.

## Firmware and offline replay

The [keyboard example](examples/keyboard.rs) links a generic STM32F303xC
application with USB keyboard and consumer interfaces, lock lights,
optional VIA raw HID and Fn + backslash to request ROM DFU. ISO uses
the backslash beside left Shift. This example keeps edits in RAM.
It has no physical persistence or update transport. It has only been
tested in software and is not qualified for physical flashing.

From the repository root in PowerShell, use the same target directory
for the standalone board and emulator crates.

```powershell
$env:CARGO_TARGET_DIR = Join-Path (Get-Location) 'target'
cargo build --manifest-path gmmk-pro-rev1/Cargo.toml --release --example keyboard --features firmware,via --target thumbv7em-none-eabihf --locked
cargo run --manifest-path emulator/Cargo.toml --release --example gmmk_pro --locked -- target/thumbv7em-none-eabihf/release/examples/keyboard --via
```

Add `iso` to the firmware features and `--iso` to the emulator arguments
for the ISO plate. Remove `via` and `--via` together for keyboard and
consumer reports only. The interpreter runs the linked Thumb code with
simulated clock, GPIO, USB packet RAM, SPI status and reset registers.
It checks device and configuration descriptors, Esc press/release, the
extra PWM page after a Caps Lock report and, with VIA, a live remap of
Esc to A. The final bootloader gesture must request a software reset.
The second boot uses a synthetic ROM vector and stops at handoff.
These checks do not exercise ROM code, real USB timing or flash writes.

## Runtime integration

1. Construct `Inputs` from the board I/O implementation and a microsecond
   delay. Use `runtime::Keyboard::default()` for the neutral keymap with
   a 5 ms debounce and a 5 ms tap. Alternatively pass application settings
   and tap time to `Keyboard::new`. The neutral defaults enable AltGr
   fallthrough and no personal remap rules.
2. Call `Keyboard::scan` with the inputs, delay and a clock returning
   wrapping millisecond and microsecond timestamps. It samples the knob
   after applying layer changes. The knob press is a regular debounced
   key. Turning it produces a tap over the currently held keys.
3. Call `Keyboard::poll` with the millisecond clock and a callback that
   accepts one complete output or returns false. Route `Output::Keyboard`
   to an eight-byte boot keyboard endpoint and `Output::Consumer` to a
   separate two-byte little-endian consumer endpoint. Neither packet has
   a report ID. Local action and text notifications go to the application.
   Fn+Backslash only reports action `0x7c00` and never invokes the loader.
4. On `Poll::Blocked`, retry the same output through `poll`. A tap's
   delay begins after its down report is accepted. Scanning continues
   through short stalls. When more than 32 items are pending, `scan`
   returns `Backpressure` before reading any pins, reserving room for
   the next complete scan. Continue draining output. Brief physical inputs
   during a prolonged stall can go unobserved. On a host change call
   `disconnect` to clear held state, partial turns and queued reports.
   The 32-bit build caps resident `Keyboard` state at 16 KiB. Budget stack,
   USB buffers and LED state separately.
5. With `via` enabled, pass each 32-byte raw HID request to
   `Keyboard::via` and return the resulting packet. Writes affect future
   presses and completed turns. Matrix writes support basic keys, modifiers,
   consumer keys, chords, valid layer selection and the bootloader
   notification. Encoder writes support HID taps. Unsupported writes
   return `0xff` without partially applying the buffer. Edits take effect
   in RAM and survive a host disconnect. VIA command 6 restores key and
   encoder defaults while preserving layer parents.

## Saving VIA edits

The [storage adapter](../gmmk-pro/src/storage.rs) requires the `via` feature. Supply
two independent slots through `runtime::storage::Storage`. Call
`keyboard.restore(&mut store)` before scanning. A fresh store returns
`Ok(false)` and keeps the application defaults. After a successful edit
or reset, `keyboard.pending_save()` lets the application coalesce changes
and call `keyboard.save(&mut store)` during an idle period. A VIA reply
acknowledges the RAM edit. Only a successful save confirms persistence.
An identical record skips writing. On a storage error, report the failure
and retry the pending save when the backend is available again.

Each 559-byte record includes all three layers of keycodes in VIA order,
both turn directions per layer, the parent graph, a layout identifier,
a wrapping sequence number and a CRC-32. The backend owns an additional
durable commit marker for each slot. Staging must invalidate the target
marker before changing its data and must leave the other slot intact.
The adapter reads back every byte before and after publishing the marker.
An interrupted marker must read as staged. A lost commit reply can be
retried without duplicating the write.

The loader ignores incomplete stages and falls back to the previous copy
on checksum failure. It refuses incompatible layouts, invalid actions,
cyclic parents and ambiguous generations, leaving live settings untouched.
CRC detects accidental corruption and provides no authentication.
The [host tests](tests/storage/mod.rs) use an in-memory backend. No
physical addresses, erase sizes or flash operations are assigned here.

The MCU crate compiles the pins from the same board YAML, reserves USB and
SWD, and checks for overlap with SPI and LED pins. The matrix uses open-drain
rows and pulled-up columns. The initial 1 µs settle time is a board tuning
choice. The 30 µs release delay follows [QMK's matrix timing](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/quantum/matrix_common.c).
Aliased pins, adjacent presses, bounce and rotation are covered by host tests.
Timing, diode polarity and direction still need a physical check.

The matrix, LED routing and pin assignments follow the
[rev1 ANSI hardware data](https://github.com/qmk/qmk_firmware/tree/3d4da6de29c8635c9cd232ce456d8fec8d31921b/keyboards/gmmk/pro/rev1/ansi)
and the [shared pin definitions](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/keyboards/gmmk/pro/config.h).
Credit to Glorious and Gigahawk. The reference VIA file confirms 320F:5044
and the 11 by 8 matrix. The [ISO layout](../gmmk-pro/iso/hardware_layout.yaml)
uses the extra switch beside left Shift and a two-row Enter key. The rev2 uses
a different MCU and bootloader.

## LED output

Call `leds::Leds::init(inputs.led_bus(), delay_us, current)` before scanning.
Use `leds::MAX_CURRENT` for the reference current or a lower value to limit
it. After rendering with `frames`, pass the result to
`leds.flush(inputs.led_bus(), &pages)` between scans. The initial flush
writes both chips. Subsequent flushes skip identical pages. A failed
initialization disables both chips. A failed transfer invalidates that
chip's cached page, so the next flush retries it using the latest colors.
These writes are synchronous. SPI status checks cannot detect a missing
or unpowered LED controller. Timing and actual light output remain untested
on hardware.

The [QMK rev1 SPI selection](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/keyboards/gmmk/pro/rev1/config.h)
uses SPI1. The shared pin definitions label PA6 as MOSI and PA7 as MISO.
The [ChibiOS SPI setup](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/platforms/chibios/drivers/spi_master.c)
puts both pins in [alternate function 5](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/platforms/chibios/drivers/spi_master.h).
Our YAML uses the hardware roles in the [STM32F303xB/C datasheet, page 38](https://www.st.com/resource/en/datasheet/stm32f303vc.pdf#page=38).
PA5 clocks the bus, PA6 receives and PA7 transmits. The STM32F303xC
[SPI and SYSCFG registers](https://github.com/STMicroelectronics/cmsis-device-f3/blob/master/Include/stm32f303xc.h)
provide no SPI1 data pin swap.

The [reference AW20216S driver](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/drivers/led/aw20216s.c)
and its [register definitions](https://github.com/qmk/qmk_firmware/blob/3d4da6de29c8635c9cd232ce456d8fec8d31921b/drivers/led/aw20216s.h)
specify mode 0, MSB first, divisor 4, a 2 ms reset delay per chip and
150 for both current and scaling. PC13 enables both drivers. Active-low
PB13 and PB14 each select one 216-byte PWM page.

Run from the repository root, with and without `--features via`.

```powershell
cargo test --locked --offline --manifest-path gmmk-pro-rev1/Cargo.toml --features via
cargo build --locked --offline --release --target thumbv7em-none-eabihf --manifest-path gmmk-pro-rev1/Cargo.toml --features via
```

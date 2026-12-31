# Add your own board or microcontroller

A board is a small Rust crate, mostly YAML, that can live in your own repository. Nobody has to approve it.

- [Is your microcontroller here already?](#is-your-microcontroller-here-already) If so, you only need a board.
- [Add a board](#add-a-board)
- [Add a microcontroller](#add-a-microcontroller)
- [Tell us it works](#tell-us-it-works)

**Before you flash anything**, find out how your keyboard enters its bootloader when its firmware is broken, and keep a copy of firmware that works. A wrong pin or memory address can leave you with a keyboard that doesn't start.

## Is your microcontroller here already?

| Microcontroller | Crate | What works |
|---|---|---|
| SAMD51J18A | [samd51j18a](../samd51j18a/) | Keys, USB, I2C for lighting, saved settings and the Drop bootloader |
| STM32F303xC | [stm32f303](../stm32f303/) | Keys, knob, USB, SPI for lighting and the jump to its bootloader. No saved settings. Tested in software only |
| WB32F3G71 | [wb32f3g71](../wb32f3g71/) | The same as STM32F303xC, with lighting over QSPI. Tested in software only |
| SN32F290 | [sn32f290](../sn32f290/) | Clock, pins, UART and SPI. No USB yet |
| RP2040, RP2350 | [rp2](../rp2/) | Key scanning only. No startup or USB yet |

If yours isn't listed, or misses something you need, [add it](#add-a-microcontroller) first.

## Add a board

You need Rust and the pinout of your keyboard. If QMK supports the keyboard, its `keyboard.json` or `config.h` has the pins, the matrix and the LED wiring.

### 1. Copy the starter

[board-starter](board-starter/) is a complete four-key keyboard for the STM32F303. Copy that folder anywhere, rename the package in `Cargo.toml` to `dittokeys-` and your keyboard's name, and run its tests:

```sh
cargo test
```

They need no keyboard. The `[patch.crates-io]` part of `Cargo.toml` takes the dittoKEYS crates from this repository, because they aren't on crates.io yet. `src/main.rs` imports `my_board`, the name under `[lib]`. If you change one, change the other too.

### 2. Describe the wiring in `board.yaml`

```yaml
---
name: My board
id: my-board
chip: stm32f303
usb: { vid: 0xffff, pid: 0x0001, release: 1.0.0 }
matrix:
  strobe: [PB0, PB1]
  read: [PA0, PA1]
  diodes: col_to_row
  settle: 1us
  release: 30us
...
```

- `strobe` pins are driven low one at a time, and `read` pins are pulled up. For the usual `COL2ROW` board in QMK, those are its rows and its columns.
- The order of the pins gives each key its row and column number, counted from 0.
- On the STM32F303 all `strobe` pins must share one port, and so must all `read` pins. The build stops if a pin is used twice or is needed for USB or debugging.
- `usb` takes your keyboard's own ids. The ones above are only for testing.
- Every YAML file here ends with `...`.

### 3. Place the keys in `hardware_layout.yaml`

```yaml
---
keys:
  a:     { m: [0, 0], at: [0, 0] }
  enter: { m: [0, 1], at: [1, 0], w: 1.5 }
...
```

`m` is the key's row and column in the matrix. `at` is where it sits, as x and y, and `w` and `h` are its size. One unit is one normal key. An ISO Enter takes a second rectangle, as in the [GMMK Pro's layout](../gmmk-pro/iso/hardware_layout.yaml).

You can also move keys and check pins in the dittoKEYS app: open the layout file first, then `board.yaml`.

### 4. Give every key something to do in `keymap.yaml`

```yaml
---
layers:
  base:
    keys:
      - [A, Enter]
      - [Layer(fn), Layer(altgr)]
  altgr:
    parent: base
    unlisted_keys: with_right_alt
    keys:
      a: { type: å, shift: Å }
  fn:
    parent: base
    keys:
      a: Consumer.PlayPause
      enter: Bootloader
...
```

- `keys` is either one list for each row of keys, from left to right, or a list of key names. A row is all the keys with the same y.
- A key that a layer leaves out does what it does on the layer's `parent`.
- Keep `altgr` as the second layer. The engine treats that one as AltGr.
- Put `Bootloader` somewhere, so you never have to open the case to flash again.
- The names of all actions are in `builtin` in [keyboard-config](../keyboard-config/src/lib.rs).

The build checks all three files, and stops at a key without a place, a row that is too short or a name it doesn't know.

### 5. Build it

Check that `memory.x` matches your chip and bootloader. Some bootloaders sit at the start of flash, and then your firmware starts after them: the Drop CTRL's starts at `0x4000`. Then build:

```sh
rustup target add thumbv7em-none-eabihf
cargo build --release --target thumbv7em-none-eabihf
```

[src/main.rs](board-starter/src/main.rs) is the whole firmware: it scans the keys, runs the engine and sends the result over USB. The WB32F3G71 is a Cortex-M3, so it builds for `thumbv7m-none-eabi`.

### 6. Flash it

The dittoKEYS app only connects to and flashes the Drop CTRL so far, so use your bootloader's own tool. For the STM32F303 that is `dfu-util`:

```sh
rustup component add llvm-tools
cargo install cargo-binutils
cargo objcopy --release --target thumbv7em-none-eabihf -- -O binary my-board.bin
dfu-util -a 0 -s 0x08000000:leave -D my-board.bin
```

Then try every key, every layer, unplugging and plugging back in, and the `Bootloader` key.

### 7. Add the rest

The starter types and plays media keys. These boards show how to do more:

| To add | Look at |
|---|---|
| A knob | `encoder` in the [GMMK Pro's board.yaml](../gmmk-pro-rev1/board.yaml), and [its input code](../gmmk-pro/src/input.rs) |
| Lighting | [is31fl3733](../is31fl3733/) with the [Drop CTRL](../drop-ctrl-v1/src/leds.rs), or [aw20216s](../aw20216s/) with the [GMMK Pro](../gmmk-pro/src/leds.rs) |
| Editing keys in VIA | the `via` feature of [gmmk-pro-rev1](../gmmk-pro-rev1/), which also writes the definition file for VIA |
| Typing text such as å | [typing.rs](../keyboard-core/src/typing.rs), used in [the Drop CTRL's firmware](../isycat/src/firmware.rs) |
| Settings that survive a restart | [the Drop CTRL's storage](../samd51j18a/src/storage.rs) |

If your keyboard has a chip that no crate here drives, write its driver as a crate of its own on `embedded-hal`, with nothing about your board in it. Then others can use it too.

## Add a microcontroller

A microcontroller is also a crate, named after the exact chip. Use an existing HAL if there's a good one: [samd51j18a](../samd51j18a/) wraps `atsamd-hal`. Without one, [stm32f303](../stm32f303/) is the smallest complete example to copy.

The starter's firmware works on your chip if your crate has these parts with the same names:

| Part | What it does |
|---|---|
| `generate_inputs(board_yaml)`, behind a `build` feature | Runs in `build.rs`. Turns the pins into `STROBES` and `INPUTS`, and the times into `SETTLE_US` and `RELEASE_US`. Refuses pins used twice and pins needed for USB or debugging. |
| `Io` | `pull_up`, `open_drain`, `drive_low`, `release` and `read`, each for a group of pins on one port |
| `startup::start()` | Sets the clocks and returns the pins and a `usb-device` bus, with USB still disconnected |
| `startup::attach()` | Connects USB, once the firmware is ready |
| `startup::delay_us()`, `cycles()` and `CPU_HZ` | Waiting and timekeeping |
| `bootloader::request()` and `enter_if_requested()` | Restarts into the bootloader without touching the flash |

Build it in this order, so that each step can be tried by itself:

1. **Pins.** Keep every register read and write behind a small trait, as [stm32f303](../stm32f303/src/lib.rs) does. Then ordinary tests can check them without a chip.
2. **Clocks and USB.** Take the settings from the manufacturer's manual, or from QMK's ChibiOS files for the chip. Link the exact source in your README. Give every wait a limit, so a bad crystal can't hang the keyboard.
3. **Bootloader.** Do this before anything that writes flash. It's your way back.
4. **SPI or I2C**, if the board has lighting.
5. **Saved settings** last. Keep two copies and never erase the good one, so losing power halfway loses nothing. Never write to the bootloader, fuses or option bytes.

Copy the starter as a test board for the chip, and change `chip`, the crate's name and `memory.x`. For a chip that isn't a Cortex-M, `src/main.rs` also needs that chip's own startup crate in place of `cortex-m-rt`.

## Tell us it works

Once your keyboard types on real hardware, [report it](https://github.com/isycat/dittoKEYS/issues/new?template=supported-board.yml), so others can find it. If a crate in this repository needed a fix for your board, send a pull request to `dev`.

To share a board, put its crate in a public repository, with `dittokeys` in its `keywords`. Share the source of the firmware along with it: dittoKEYS is [AGPL-3.0](../LICENSE), and so is firmware built on it.

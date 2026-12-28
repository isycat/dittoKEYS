# GMMK Pro

The [rev1](../gmmk-pro-rev1) and [rev2](../gmmk-pro-rev2) crates use these
plate definitions and the same scanning, reporting and LED code. Each MCU
crate supplies its own GPIO and serial peripheral implementation. The plate
data follows Glorious and Gigahawk's [QMK board definitions](https://github.com/qmk/qmk_firmware/tree/3d4da6de29c8635c9cd232ce456d8fec8d31921b/keyboards/gmmk/pro).
Both plates use an 11 × 8 matrix and have 16 side LEDs. The knob press is
a switch without an LED.

| Plate | Switches | Key LEDs | Layout | Generic keymap |
| --- | ---: | ---: | --- | --- |
| ANSI | 83 | 82 | [hardware_layout.yaml](hardware_layout.yaml) | [keymap.yaml](keymap.yaml) |
| ISO | 84 | 83 | [iso/hardware_layout.yaml](iso/hardware_layout.yaml) | [iso/keymap.yaml](iso/keymap.yaml) |

Use the revision crate's default features for ANSI, `iso` for ISO and
`via` for the optional protocol. The generic maps expose Fn + backslash
as a bootloader action, using the key next to left Shift on ISO. The runtime
only emits the action. The application owns the reset policy.

## Personal keymaps

Implement `Board<L>` to supply a factory keymap and both knob directions
for each layer. Forward the switch table and hardware revision from the
selected board. A profile that uses additional action codes must permit
them explicitly in `valid_action`. Create `runtime::Keyboard<Profile, L>`
and pass it the revision's `input::Inputs`. The [rev1 guide](../gmmk-pro-rev1/README.md)
covers scan, polling and persistence. VIA storage defaults to three layers.
For other counts use `Storage<{ record_len(L) }>` with matching record
buffers. The data format preserves the original rev1 ANSI identity while
rejecting records for another revision, plate or set of named layers.

## Firmware replay

With stock `thumbv7em-none-eabihf` and `thumbv7m-none-eabi` targets and the
dependencies cached, run the following from the repository root.

```powershell
cargo run --manifest-path gmmk-pro/Cargo.toml --locked --offline --example check
```

The [check example](examples/check.rs) builds and replays all eight generic
combinations of MCU, plate and VIA. `GMMK_REV2_SYSROOT` can optionally point
to an extracted stock Rust sysroot for the Cortex-M3 target. The runner
keeps build outputs under `target/gmmk-check` and never opens a device.

The [emulator](../emulator/examples/gmmk_pro.rs) loads the linked ELF
directly into the Thumb interpreter with the selected MCU's memory bounds.
It simulates clock readiness, GPIO, USB packet RAM or indexed FIFOs, SPI
status and a software reset. It checks control transfers, lock reports,
Esc press and release, and a live Esc-to-A remap for VIA builds. The final
Fn shortcut checks the handoff to a synthetic bootloader vector. It does
not execute a bootloader or test real USB timing, persistence or flashing.
The measured stack peak applies only to the tested path.

Use `--personal` when replaying the personal profile's 29-byte keyboard
report. Its saved ISO matrix retains the ANSI bootloader binding at a
position without a switch. For ISO, that trace temporarily sets a live
Fn + Esc bootloader binding through VIA before trying the shortcut.

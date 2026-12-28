# Personal GMMK Pro firmware

The personal map and the original VIA definition share one 11 × 8 matrix.
Each board crate supplies the physical keys, GPIOs, LED routing and USB release.
The target picks the MCU. Use `iso` for the ISO plate, or omit it for ANSI.

Run these examples from this directory. They build ARM executables for the emulator.

```sh
cargo build --locked --release --example keyboard --features firmware,via --target thumbv7em-none-eabihf
cargo build --locked --release --example keyboard --features firmware,via,iso --target thumbv7m-none-eabi
```

The first command selects rev1 (STM32F303). The second selects rev2 (WB32F3G71).
Add `emdash` to match the newer rev1 ANSI image with AltGr+Minus,
Shift+AltGr+Minus and Fn+Esc. The four earlier images put the bootloader
action on Fn+Backslash at row 10, column 2. That switch is absent on ISO.

The example applies edits in RAM. It rejects a VIA save request when no
storage driver is present. The original lighting menu lists 44 effects.
The renderer accepts IDs 1, 5, 12–15, 19, 23, 34 and 41, plus 0 for off.
Other IDs return the VIA unhandled status. The initial palette and paint
timeout come from the shared personal features YAML.

To check the original four images, the em dash image and the VIA menu IDs,
set `DITTOKEYS_GMMK` to the reference repository's `gmmk-pro` directory and run
`cargo test --locked --features via -- --include-ignored`.

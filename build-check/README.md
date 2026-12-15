# Firmware build checks

Run from the repository root with stock Cargo, the `thumbv7em-none-eabihf` standard library and the locked crates cached locally. This developer tool runs offline and has no access to a keyboard.

```powershell
cargo run --offline --locked --manifest-path build-check/Cargo.toml
```

Each run gets a new directory under `target/build-check`. The console prints its path. Each of `native`, `via` and `both` contains a linked ELF and an application-only binary checked by `firmware-image`. VIA builds include the generated `via.json`.

`timings.csv` records wall time for Cargo release builds. The first build uses a fresh target directory. The remaining two modes reuse compiled dependencies. Pass `-- --cold-all` to give each mode its own fresh target directory. These times exclude workspace staging, image validation and emulation. They include Cargo startup, build scripts, compilation and linking.

The warm checks first change Caps from F24 to F23 in the staged keymap. The next build changes only the Rust game mode code to substitute F2 instead of F1. Both edits must change the application binary. A final build restores both files and requires a byte-for-byte match with the original application. The `edit`, `rust-edit` and `restore` directories contain those separate outputs. The original checkout stays unchanged.

## Optional ARM replay

Build the [emulator](../emulator/README.md) first. Use `-- --emulate` to run the suite after a build, or replay an existing run. A local v12 reference is expected under the sibling `keyboard-firmware/isycat` directory. Override that path with `--reference`.

```powershell
cargo run --offline --locked --manifest-path build-check/Cargo.toml -- --replay target/build-check/<run> --reference path/to/massdrop_ctrl_isycat_v12_emdash.bin
```

The suite compares all three builds with the reference, exercises the second hub port, navigation, media, symbols and timing, then tests HID, raw HID traffic and reboots with three simulated storage layouts for both protocols. A failure returns a nonzero exit code. The comparison cannot verify physical timing, bootloader behavior or flash safety.

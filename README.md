# dittoKEYS

[Backlog](https://dittospace.isy.cat/p/dittokeys/items) · [Board](https://dittospace.isy.cat/p/dittokeys/board) · [Specification](docs/spec/SPEC.md)

Rust keyboard firmware and a shared [Compost](configurator/) desktop and WebAssembly configurator. Work on `dev` starts with the Drop CTRL v1. The [specification](docs/spec/SPEC.md) tracks design decisions and the [ARM comparison](emulator/README.md) explains how to replay the owner's working v12 firmware.

**Development builds only.** Physical enumeration, power behavior, timing, persistent writes and bootloader recovery still need hardware verification. Keep your working firmware. The update simulator works on synthetic memory. The app can write settings to compatible firmware when you explicitly apply them.

## Try the editor

From the repository root with a stable Rust development toolchain, run

```powershell
cargo run --locked -p configurator
```

For a single-file Windows build, use a 64-bit MSVC Rust toolchain with the locked crates cached locally. To include firmware and VIA definitions, set `DITTOKEYS_BUNDLE` using the [bundle instructions](build-check/README.md#bundle-the-verified-firmware) first. Run this from the repository root and launch `dist\windows\dittoKEYS.exe`.

```powershell
cargo run --offline --locked --manifest-path windows-package/Cargo.toml
```

The packager checks the executable for dynamic C runtime imports before copying it. Keep the output directory dedicated to the executable. The app uses Windows graphics and HID services. Editing settings needs no Rust installation or VM. Compiling custom Rust code still requires the separate `build-vm` assets.

For dedicated loader test hardware only, append `--features loader-test` to the packaging command. This enables experimental update operations and uses a separate Cargo cache under `target\loader-test\windows`. The test executable goes to `dist\windows-test\dittoKEYS.exe`.

To measure page switches, scrolling, idle frames and live lighting locally, run the GPU benchmark on an otherwise idle machine. It times input through frame submission and excludes display synchronization and pixel readback.

```powershell
cargo test --locked --release --config profile.release.opt-level=3 -p configurator performance::interactions -- --ignored --nocapture --test-threads=1
```

Editing a local profile needs no device. For the [web preview](web-package/README.md), install the `wasm32-unknown-unknown` target, then run

```powershell
cargo run --locked --manifest-path web-package/Cargo.toml
cargo run --locked --manifest-path web-package/Cargo.toml --example preview
```

Open [127.0.0.1:8080](http://127.0.0.1:8080/). To include exportable images and VIA definitions in either app, follow the [bundle instructions](build-check/README.md#bundle-the-verified-firmware) before building.

## Build and test the CTRL firmware

Install the `thumbv7em-none-eabihf` Rust target. The following commands build the combined image and exercise the host tests.

```powershell
cargo build --locked --release --target thumbv7em-none-eabihf -p isycat
cargo test --locked --workspace
cargo test --locked --manifest-path firmware-image/Cargo.toml
```

For a single protocol append `--no-default-features --features via` or `--no-default-features --features native` to the firmware build. The [build matrix](build-check/README.md) measures all three variants, checks reproducibility after edits and runs optional ARM comparisons. The [image tools](firmware-image/README.md) validate linked addresses and simulate recovery offline.

## Where to make changes

| Area | Source |
|---|---|
| Key processing and host reports | [keyboard-core](keyboard-core/src/) |
| YAML validation and compile-time generation | [keyboard-config](keyboard-config/src/) |
| PCB wiring, stock keymap and layout | [drop-ctrl-v1](drop-ctrl-v1/) |
| Processor, lighting and USB hub drivers | [samd51j18a](samd51j18a/), [is31fl3733](is31fl3733/), [usb2422](usb2422/) |
| Personal map, features and firmware entry point | [isycat](isycat/) |
| Shared editor and device connections | [configurator](configurator/src/) |
| Isolated custom Rust builds under development | [Guest preparation](docs/build-guest/README.md), [request format](build-guest/README.md), [desktop launcher](build-vm/README.md) |

Custom Rust builds in the app require separately prepared VM assets. The end-to-end desktop and browser build times remain unverified.

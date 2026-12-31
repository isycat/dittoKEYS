<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/title-dark.svg"><img alt="dittoKEYS, experimental" src="docs/readme/title-light.svg" width="838"></picture></p>

<h3 align="center">Bind keys in ways QMK and VIA can't.<br>Flash from your browser. Own your firmware.</h3>

<p align="center">
  <a href="https://github.com/isycat/dittoKEYS/releases/latest"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/button-download-dark.svg"><img alt="Download" src="docs/readme/button-download-light.svg"></picture></a>
</p>

<p align="center"><a href="https://ditto.tools/">learn more about ditto.</a></p>

<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/app-dark.webp"><img alt="Lighting a Drop CTRL keyboard in dittoKEYS" src="docs/readme/app-light.webp" width="838"></picture></p>

**Supported boards: Drop CTRL v1.** The GMMK Pro (rev1 and rev2, ANSI and ISO) runs in an emulator but hasn't been tried on a
real keyboard, and the AK820 Pro is in progress.<br>
[Add your own board or microcontroller](docs/new-board.md) · [Report a newly supported board](https://github.com/isycat/dittoKEYS/issues/new?template=supported-board.yml)

**Any key can type anything.** Put ö, an em dash or ¯\\\_(ツ)\_/¯ on a key, and on Windows the keyboard types it with no special
layout and no helper app. Some symbols need a one-time Windows setting.

**Layers fall through to where you say.** Every layer has a parent, and its unset keys use the parent's, however you
switched to it.

**Settings live on the keyboard.** They survive a new firmware. The keyboard describes itself to the app, so there is no
definition file to load.

**No gate keepers.** Anyone can publish support for a keyboard as a Rust crate, with no central list to get onto. The
firmware is yours to change, build and flash.

The firmware and the app are both written in Rust. The app runs on Windows and in the browser.

**Development builds only.** Physical enumeration, power behavior, timing, persistent writes and bootloader recovery still need hardware verification. Keep your working firmware. The update simulator works on synthetic memory. The app can write settings to compatible firmware when you explicitly apply them.

[Specification](docs/spec/SPEC.md) · [Comparison with the v12 firmware](emulator/README.md) · [AGPL-3.0](LICENSE)

## Try the editor

From the repository root with a stable Rust development toolchain, run

```powershell
cargo run --locked -p configurator
```

For a single-file Windows build, use a 64-bit MSVC Rust toolchain with the locked crates cached locally. To include firmware and VIA definitions, set `DITTOKEYS_BUNDLE` using the [bundle instructions](build-check/README.md#bundle-the-verified-firmware) first. Run this from the repository root and launch `dist\windows\dittoKEYS.exe`.

```powershell
cargo run --offline --locked --manifest-path windows-package/Cargo.toml
```

The packager checks the executable for dynamic C runtime imports before copying it. Keep the output directory dedicated to the executable. The app uses Windows graphics and HID services. Editing settings needs no Rust installation or VM. The released programs for Windows, Linux and macOS [update themselves](release-updates/README.md). Compiling custom Rust code still requires the separate `build-vm` assets.

The Windows app and web build include the experimental Drop CTRL v1 updater. It verifies the device and recovery data before asking you to confirm a flash. Physical recovery still needs testing.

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
| Key processing and host reports | [dittokeys-core](keyboard-core/src/) |
| YAML validation and compile-time generation | [dittokeys-config](keyboard-config/src/) |
| PCB wiring, stock keymap and layout | [drop-ctrl-v1](drop-ctrl-v1/) |
| Processor, lighting and USB hub drivers | [samd51j18a](samd51j18a/), [is31fl3733](is31fl3733/), [usb2422](usb2422/) |
| Personal map, features and firmware entry point | [isycat](isycat/) |
| Shared editor and device connections | [configurator](configurator/src/) |
| Signed releases and the desktop program's updates | [release-updates](release-updates/README.md) |
| Firmware crates on crates.io | [release-crates](release-crates/README.md) |
| Isolated custom Rust builds under development | [Guest preparation](docs/build-guest/README.md), [request format](build-guest/README.md), [desktop launcher](build-vm/README.md) |

Custom Rust builds in the app require separately prepared VM assets. The end-to-end desktop and browser build times remain unverified.

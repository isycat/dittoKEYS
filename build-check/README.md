# Firmware build checks

Run from the repository root with stock Cargo, the `thumbv7em-none-eabihf` standard library and the locked crates cached locally. This developer tool runs offline and has no access to a keyboard.

```powershell
cargo run --offline --locked --manifest-path build-check/Cargo.toml
```

Each run gets a new directory under `target/build-check`. The console prints its path. Each of `native`, `via` and `both` contains a linked ELF and an application-only binary checked by `firmware-image`. VIA builds include the generated `via.json`. The Cargo output used to build them is deleted when the run ends, even if it fails. The next run also deletes any left by a run that was killed more than a day earlier.

`timings.csv` records wall time for Cargo release builds. The first build uses a fresh target directory. The remaining two modes reuse compiled dependencies. Pass `-- --cold-all` to give each mode its own fresh target directory. These times exclude workspace staging, image validation and emulation. They include Cargo startup, build scripts, compilation and linking.

Check the CSV locally with `cargo run --offline --locked --manifest-path build-check/Cargo.toml -- --check-times target/build-check/<run>/timings.csv 60 10`. The initial development limits are 60 seconds for an empty Cargo target directory and 10 seconds for each shared-cache build, YAML edit, Rust edit and restore. This check covers stock host Cargo. Separate VM measurements are required for the end-user build budget.

The warm checks first change Caps from F24 to F23 in the staged keymap. The next build changes only the Rust game mode code to substitute F2 instead of F1. Both edits must change the application binary. A final build restores both files and requires a byte-for-byte match with the original application. The `edit`, `rust-edit` and `restore` directories contain those separate outputs. The original checkout stays unchanged.

## Bundle the verified firmware

Set `DITTOKEYS_BUNDLE` to the absolute path of a completed run before building the configurator. Use the directory printed above, replacing `<run>` in this PowerShell example. Cargo runs the configurator build script in its own crate directory, so a repository-relative path can point to the wrong location.

```powershell
$env:DITTOKEYS_BUNDLE = (Resolve-Path -LiteralPath 'target/build-check/<run>').Path
cargo build --locked -p configurator
cargo run --locked --manifest-path web-package/Cargo.toml
Remove-Item Env:DITTOKEYS_BUNDLE
```

The desktop executable and the browser package in `target/web` include native, VIA-only and combined images. Keep the entire build directory. The configurator build compares the firmware inputs in `source` with the checkout, checks each binary against its linked ELF and restored copy, and requires identical generated VIA definitions. Run the matrix again after editing firmware sources or the workspace manifest or lockfile. These checks detect stale artifacts and accidental changes. They cannot authenticate a bundle from an untrusted source.

Install the `wasm32-unknown-unknown` target for the browser build.

## Optional ARM replay

The runner starts up to six independent emulator processes. Each trace uses the same executable snapshot. The printed replay directory contains one numbered log per scenario. The runner finishes the remaining comparisons if one fails and returns a failing exit code at the end.

The paired benchmark sweeps USB poll offsets of 0, 250, 500 and 750 µs. At each offset it checks for identical reports, comparable LED traffic on both drivers, lower median and p99 scan instruction counts, and lower median and p95 modeled host latency on both press and release. A separate Rust-only trace adds sustained raw HID traffic.

The same sweep also compares every keyboard report from 64 repeated arrow taps with held modifiers against v12 for both the combined and VIA-only builds. Each trace checks for comparable LED traffic and warns about each median or tail latency that ties or exceeds v12. Add `--compare-remaps` to make any such miss fail the run. This option also enables emulation. To repeat the comparison on existing binaries, run `cargo run --locked --offline --manifest-path build-check/Cargo.toml -- --replay target/build-check/<run> --compare-remaps`. Each log includes both images' modeled timings even when a threshold fails.

Two storage traces change the A binding to B, switch between the native-only and VIA-only binaries in each direction and check the new binding after a cold reboot. Each pair shares only the emulated flash journal. The second boot must leave it byte-for-byte unchanged.

The three first-boot checks populate the in-memory image with a C binding on the physical A key. The host reads it through the selected protocol, changes it to B, and checks for B again after a simulated cold boot with the same application and retained storage. No test writes to hardware or modifies the input image.

All three builds exercise Fn+Esc on tap and hold and Fn+B on release against the original v12 image. The separate `saved-via` fixture exercises the reference earlier transparent Fn+Esc mapping. The emulator checks the reset cookie and system reset request, then stops before executing the physical bootloader.

### Measured CTRL run at 6a2b883

All 35 scenarios passed with rustc 1.100.1. The reference was the reference Drop CTRL v12 firmware binary (SHA-256 `114113b7976badf759cdf2b97841aa05dc3ff5cca75ca3179ff0ff7263cc78e3`). The 127,620-byte combined image had SHA-256 `13fc16efbb9348ef20586351dca897e496a66761b6c9d3e488a5ab953803b277`. The smallest observed gap from static RAM to the stack across Rust traces was 42,512 bytes. This is path coverage only.

| Warm workload | v12 | Rust | Rust with 644 raw HID replies |
|---|---:|---:|---:|
| LED frames per second | 99.9 | 100.4 | 100.4 |
| Scan instructions, median | 15,565 | 9,944 | 9,945 |
| Scan instructions, p99 | 18,374 | 13,079 | 13,679 |
| Modeled host press, median / p95 (µs) | 6,315 / 7,054 | 5,780 / 6,301 | 5,863 / 6,328 |
| Modeled host release, median / p95 (µs) | 6,109 / 6,945 | 5,835 / 6,287 | 5,808 / 6,260 |

The table uses the zero-offset USB poll. At each of the four offsets the paired workload produced 128 identical reports. Both median and p95 host latency improved on press and release at every offset. The [timing model](../emulator/README.md#interpreting-timing) assumes two cycles per instruction and distinct CPU frequencies. The v12 path bypasses the USB stack. Physical timing, actual flash operations and bootloader recovery remain unverified.

Six more traces exercise [synthetic storage delays](../emulator/README.md#storage-stalls-and-recovery). During journal rollover with a 12 ms erase and 500 µs per page, the longest scan gap was 12,189 µs with native settings and 12,178 µs with VIA. Both recovered the previous binding after each incomplete page sequence. Outside rollover, native upload processing still produced a 7,566 µs gap. The warm typing numbers above exclude configuration saves.

Prepare the [emulator prerequisites](../emulator/README.md) first. Every replay builds the emulator offline before copying it so new scenarios cannot silently run an old baseline. Use `-- --emulate` to run the suite after a build, or replay an existing run. A local v12 reference is expected under the sibling `keyboard-firmware/isycat` directory. Override that path with `--reference`.

```powershell
cargo run --offline --locked --manifest-path build-check/Cargo.toml -- --replay target/build-check/<run> --reference path/to/massdrop_ctrl_isycat_v12_emdash.bin
```

The suite compares all three builds with the reference. It exercises all 87 switches, navigation, media, symbols, held AltGr, timing, USB suspend and simulated supply drops on both hub orientations. It also tests host-authorized remote wake, HID, raw HID traffic, VIA macro persistence and reboots with three simulated storage layouts for both protocols. A failure returns a nonzero exit code. The comparison cannot verify physical timing, bootloader behavior or flash safety.

# STM32F303 keyboard GPIO

The firmware side is a dependency-free `no_std` library. Board crates use
the `build` feature only in their build dependencies to compile the matrix
and encoder groups from YAML. Each group shares one port so a sample is a
single register read. The driver supports GPIO A–C on STM32F303.

The register layout follows [ST's STM32F303xC CMSIS definitions](https://github.com/STMicroelectronics/cmsis-device-f3/blob/master/Include/stm32f303xc.h).
Only the Cortex-M target exposes `Hardware::take`. The caller owns clock
and GPIO initialization and provides the board-specific delay source.
Host tests exercise the same operations on a register map.

```powershell
cargo test --locked --manifest-path stm32f303/Cargo.toml --features build
cargo check --locked --manifest-path gmmk-pro-rev1/Cargo.toml --target thumbv7em-none-eabihf --features via
```

# RP2040 and RP2350 keyboard input

The two MCU crates use the SIO peripheral. The shared `rp2-matrix` crate
scans a direct active-low matrix in the order specified by the board. The
firmware path needs no allocator. Only the build feature uses yaml-rust.

Board packages pass the same board YAML to `rp2_matrix::inputs` and the
keymap compiler. The [compile tests](tests/compile) exercise generated
constants, both halves of RP2350 SIO and the actual scan functions using
synthetic data. Their pins and timings do not describe production hardware.

Specify `chip: rp2040` or `chip: rp2350` with `package: A` or `package: B`
for RP2350. List pins as GP numbers in `matrix.strobe` and `matrix.read`.
Set `diodes: col_to_row`, a positive `settle` duration and a `release`
duration in microseconds, including the unit suffix. The compiler reserves
declared bus signals, knob contacts, LED control pins, external `flash.cs`
and the LCD's `cs`, `dc`, `reset` and `backlight`. The named values in
`leds.chips`, `switches`, `charge` and `indicators` are GPIOs. Put any
other onboard connections that must remain untouched in `reserved_pins`.

When the board's flash geometry is known, add its [UF2 settings](../firmware-image/README.md#export-and-verify-rp2040-or-rp2350-uf2)
under `uf2` in the same file. Pin selection, scanner generation and UF2
export all check this section against the declared chip. The editor can
still work on the matrix before those settings are available.

Board startup owns mux selection, safe initial pad state and pull-ups.
Give the scanner exclusive access across both cores. It clears the output
latches while the rows are released, enables just the selected low output,
samples the inputs after settling, then releases the output. It never
actively drives an inactive row high. The input banks have separate reads
when columns span both halves. Feed the resulting row masks to the
keyboard engine for debounce and key mapping.

The register definitions follow Raspberry Pi's [RP2040 SIO](https://github.com/raspberrypi/pico-sdk/blob/master/src/rp2040/hardware_regs/include/hardware/regs/sio.h)
and [RP2350 SIO](https://github.com/raspberrypi/pico-sdk/blob/master/src/rp2350/hardware_regs/include/hardware/regs/sio.h).
The [RP2040](https://github.com/raspberrypi/pico-sdk/blob/master/src/rp2040/hardware_regs/include/hardware/platform_defs.h)
and [RP2350](https://github.com/raspberrypi/pico-sdk/blob/master/src/rp2350/hardware_regs/include/hardware/platform_defs.h)
package limits keep flash pins out of the scan masks.

Run `cargo test --manifest-path rp2/Cargo.toml --workspace --all-features`.
The compile fixture also builds as a library for `thumbv6m-none-eabi`,
`thumbv8m.main-none-eabihf` and `riscv32imac-unknown-none-elf`. It has no
boot code or USB transport. Use the [UF2 tools](../firmware-image/README.md)
only with a linked board image and verified flash geometry.

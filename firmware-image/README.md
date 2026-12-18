# Offline firmware image tools

## Export and verify RP2040 or RP2350 UF2

Use the optional `rp2-cli` feature with a trusted, contiguous raw flash
binary from the board build. Supply the board's `board.yaml` and the
address of the first byte from the linker map. Use local files only.
Writing a UF2 directly to a bootloader volume can trigger an update.

The following YAML shows **synthetic test values** for two sectors.
Replace them with the board's documented values. Do not infer the available
space from the binary, the UF2 file or the maximum supported XIP window.

```yaml
---
name: Test fixture
chip: rp2040
matrix:
  strobe: [GP1]
  read: [GP2]
  diodes: col_to_row
  settle: 3us
  release: 1us
uf2:
  family: rp2040
  flash_bytes: 8192
  application_start: 0x10000000
  application_end: 0x10001000
...
```

The board editor and scanner validate the same `uf2` fields. On RP2350
specify `package: A` or `package: B` alongside `chip: rp2350`. Keep all
flash fields inside `uf2`. The command also accepts older standalone
descriptors with only the flash fields at the top level.

- `flash_bytes` is the physical flash capacity in bytes, in whole 4 KiB
  sectors up to 16 MiB. The allowed application range uses XIP addresses
  and excludes the end address. It must contain whole sectors and exclude
  reserved data. The linker origin must equal `application_start`.
- On RP2350 choose exactly one of `rp2350-arm-secure`,
  `rp2350-arm-nonsecure` or `rp2350-riscv`. Also specify
  `rp2350_e10: false` if the board does not require the workaround.
  Otherwise supply the start address of a dedicated, unpartitioned
  4 KiB sector outside the application, such as `rp2350_e10: 0x10001000`
  in the synthetic geometry above. The ROM can erase this sector.
  Omit the field for RP2040.
- Use a single YAML mapping up to 8 KiB ending with `...`. Numbers must
  be integers. Unknown and duplicate keys fail validation.

Run from the repository root in PowerShell, replacing the paths and
linker origin with those for your board.

```powershell
cargo build --locked --offline --manifest-path firmware-image/Cargo.toml --features rp2-cli
$tool = "firmware-image/target/debug/firmware-image.exe"
$origin = "0x10000000"
& $tool --uf2 board.yaml linked.bin $origin
& $tool --uf2 board.yaml linked.bin $origin new.uf2
& $tool --verify-uf2 board.yaml linked.bin $origin new.uf2
```

The first command using `$tool` checks the image in memory. The second
creates a new file without overwriting an existing file and verifies
the bytes read back. The third checks an existing file against the same
trusted inputs. Each checks family, addresses, block order and count,
payload, zero padding and any E10 block. The validator accepts only this
canonical encoding. A raw binary cannot prove its own origin or target.
These checks do not authenticate firmware, validate boot metadata or
verify hardware, partitions, address translation or reserved sectors.

Run the integration tests with
`cargo test --locked --offline --manifest-path firmware-image/Cargo.toml --features rp2-cli`.
The default Drop CTRL CLI does not require this feature.

## Drop CTRL v1 update tests

Run the opt-in interruption sweep from the repository root with a local copy
of the working QMK v12 application and a completed [build-check](../build-check/README.md)
matrix. Replace the two paths with local values. The third argument specifies
the simulated SmartEEPROM SBLK value (0 through 7). The example assumes 1.

```powershell
cargo run --offline --locked --release --manifest-path firmware-image/Cargo.toml --example interruptions -- "path/to/v12.bin" "target/build-check/run-directory" 1
```

The harness checks the v12 SHA-256 fingerprint and compares each raw
`isycat.bin` to its validated `isycat.elf` payload in `native`, `via` and
`both`. It checks an uninterrupted installation and restore first. It then
interrupts each operation in turn, once during installation and once in a
separate sweep during restoration. Each erase and program stops after 17
bytes, including the final vector page write. Each verification stops before
the read. A fresh restore must reproduce all 256 KiB of simulated memory.
Any mismatch or missing input exits with failure.

The model uses synthetic bootloader and storage contents. This test never
contacts a keyboard. It cannot verify physical recovery, arbitrary bit
failures during power loss, or whether the application will boot.

### Test the serial driver offline

Set `DITTOKEYS_V12` to the known v12 binary and `DITTOKEYS_BUNDLE` to the
directory containing the three protocol folders. From the repository root run

```powershell
cargo test --locked --manifest-path firmware-image/Cargo.toml --features loader-test
cargo test --locked --manifest-path firmware-image/Cargo.toml --features loader-test v12_install -- --ignored --nocapture
```

The second command installs each image through a simulated serial peer and
restores the original bytes with a fresh session. Neither command opens a
port. The peer models commands and flash contents. Actual controller timing,
ECC faults and bootloader support for direct register writes require a spare
board and an independent recovery method.

To replay the owner's December 17 update and fallback cases, set
`DITTOKEYS_CTRL_DUMP` to the 212,992-byte application region captured from
`0x4000..0x38000`. Keep it local because firmware can contain personal data.
The test reproduces the mismatch against QMK v12 and verifies automatic
backup, installing either image and cold recovery in a memory peer.

```powershell
cargo test --locked --offline --manifest-path firmware-image/Cargo.toml --features loader-test captured_ctrl_update_fallback_and_cold_restore -- --ignored
```

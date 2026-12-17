# Offline Drop CTRL v1 update tests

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

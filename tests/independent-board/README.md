# Independent board smoke test

This three-key fixture has its own Cargo workspace and lockfile. Its only runtime dependency is `dittokeys-core`. The build calls `dittokeys-config` to compile the board's YAML. The local Cargo patches let both crates resolve offline before publication.

Run from the repository root with the dependencies cached locally.

```powershell
cargo test --offline --locked --manifest-path tests/independent-board/Cargo.toml
cargo test --offline --locked --manifest-path tests/independent-board/Cargo.toml --features via
cargo tree --offline --locked --manifest-path tests/independent-board/Cargo.toml --features via --edges normal
```

With the ARM standard library installed, also check the board as a `no_std` library.

```powershell
cargo check --offline --locked --manifest-path tests/independent-board/Cargo.toml --features via --target thumbv7em-none-eabihf
```

The fixture exercises a sparse matrix with reversed electrical and visual order, layer inheritance, shifted text, a boot report, VIA definition generation and a remap followed by reset. It has synthetic pins and USB identifiers and no firmware entry point.

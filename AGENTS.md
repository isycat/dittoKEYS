# Working on dittoKEYS

`dittoKEYS` is Rust keyboard firmware and a shared Compost desktop and WebAssembly configurator.

## Guidelines

- Keep design decisions documented in [the specification](docs/spec/SPEC.md).
- Verify firmware changes against the emulator (`build-check` / `emulator`) and keep `cargo test --workspace` passing with `-D warnings`.
- Distinguish emulation from physical hardware verification; never flash hardware automatically in tests or CI.
- Use Conventional Commits and push development work to `dev`.

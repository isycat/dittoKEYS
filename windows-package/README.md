# Windows package

Run these commands from the repository root in a trusted release checkout.
Use a 64-bit Windows MSVC Rust toolchain. Point `DITTOKEYS_BUNDLE` at a
completed [build-check](../build-check/README.md) directory to include the
three prebuilt firmware options and the VIA definition.

```powershell
cargo run --offline --locked --manifest-path windows-package/Cargo.toml
cargo run --offline --locked --manifest-path windows-package/Cargo.toml -- --verify-gui
```

Distribute only `dittoKEYS.exe`. Connecting a keyboard creates a private
`dittoKEYS.paired` beside the executable. Rebuilding preserves it.

The first command builds the GUI into `dist/windows`. The second reads the PE
without launching it. It checks the architecture, static C runtime imports
and current game mode source. When `DITTOKEYS_BUNDLE` is set, all three raw
firmware images and the combined VIA definition must occur byte-for-byte in
the executable.

## Include the isolated source compiler

Prepare a trusted [desktop VM kit](../build-vm/README.md) containing the
native QEMU executable, its DLLs, notices, firmware directory, Linux kernel
and [prepared root.raw](../docs/build-guest/README.md). Include matching
resume files if available. Use a dedicated kit directory containing only
redistributable release files. Review and authenticate the kit independently.
The following command copies its entire contents and **runs its QEMU
executable** to test the copied package. Never point it at a user project or
an unverified download.

```powershell
cargo run --offline --locked --manifest-path windows-package/Cargo.toml -- --compiler D:\release\trusted-vm
```

The packager stages the existing GUI with the VM in a sibling `build-vm`
directory, exactly where the app looks for it. It rejects symlinks, Windows
reparse points and incomplete kits. It uses the app's VM launcher with a
30-second startup deadline and a 60-second timeout per request. The staged
VM must build native and combined firmware from the release source, apply
a game mode change and restore each original binary exactly. The packager
prints backend, resume status, startup and all six request timings per backend.
If WHPX starts, the packager repeats those builds in a fresh software VM
and requires identical firmware for both the original and the edited source.
If startup already used software emulation, only that path is verified.
Verify each supported Windows environment separately, including a clean
machine without a host development toolchain.

Success creates `dist/windows-compiler`. Distribute that entire directory.
The command never replaces an existing compiler package. Failed staging
directories remain under `target/windows-compiler-<pid>` for diagnosis.
The repository does not include a production QEMU kit.

## Checks

```powershell
cargo test --offline --locked --manifest-path windows-package/Cargo.toml
# With a packaged Windows executable and DITTOKEYS_BUNDLE
cargo test --offline --locked --manifest-path windows-package/Cargo.toml packaged_gui_and_firmware -- --ignored
```

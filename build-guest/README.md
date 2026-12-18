# Compiler guest

The editor supplies a UTF-8 replacement for `isycat/src/game_mode.rs` and selects native or combined firmware. Only the guest launches Cargo. No project path, compiler flags or shell command can be supplied by the editor.

## Image contents

Use the [release image assembly guide](../docs/build-guest/README.md) for staging, provisioning, prewarming and verification.

The [Debian base assembler](debian/README.md) prepares the `base/` archive and can cross-link the Linux workers with stock Rust on Windows. The guest still needs its own Linux-hosted Rust toolchain, isolated warmup and disk packaging.

- Install the guest executable as `/usr/bin/ditto-build` inside Linux. Use a matching Linux target for each desktop architecture and i686 Linux for CheerpX.
- Install stock Cargo, rustc, rust-lld and the `thumbv7em-none-eabihf` standard library under `/opt/rust`. Include the host linker and system libraries needed for Cargo build scripts.
- Give UID/GID 1000 a writable `/work`, an empty Cargo home at `/work/cargo` and the staged firmware workspace with vendored dependencies at `/work/dittoKEYS`. Prebuild both profiles at these exact paths. Keep user credentials and host Cargo configuration out of the image.
- For the [desktop runtime](../build-vm/README.md), prepare a writable in-memory overlay over the read-only root and grant the worker access to `/dev/virtio-ports/ditto.build`. Start the executable with no arguments.
- For the browser, create `/input`, `/output`, `/dev` and `/proc` mount points. The worker runs as UID/GID 1000 with `--browser`. Serve the prepared ext2 image next to the web application with HTTP byte ranges. Set `DITTOKEYS_WEB_IMAGE` at build time to its versioned filename without the extension. Use only letters, digits, underscores and hyphens. Change the name whenever the image changes to avoid reusing an incompatible IndexedDB overlay. The [CheerpX quickstart](https://cheerpx.io/docs/getting-started) lists the required COOP and COEP headers.

## Browser worker protocol

For each CheerpX build generate a fresh random 16-byte ID. Write the ID followed by the complete `DKB1` request to `/input/request` using `browser_request`. Run the worker with `--browser`. Only on successful exit read `/output/response`, bounded by `BROWSER_REPLY_LIMIT`. The worker prefixes both `DKR1` images and compiler diagnostics with the request ID. Pass the original ID and the whole response to `browser_payload`, then pass the returned slice to `verify`. A zero ID, stale reply or malformed image fails verification. The ID detects stale results in persistent browser storage and provides no authentication.

Deploy the updated i686 worker and browser together under a fresh image name. Desktop serial builds continue to use unprefixed requests and replies.

## Verification

`cargo test --locked --manifest-path build-guest/Cargo.toml` tests the shared request and response format. `cargo check --locked --manifest-path build-guest/Cargo.toml --target i686-unknown-linux-gnu --target x86_64-unknown-linux-gnu` also checks the worker body. These tests do not boot or produce the Linux images. The checkout currently lacks packaged runtimes and prepared compiler disks.

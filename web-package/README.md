# Web preview

From the repository root, package the configurator and run the optional
standard-library preview server in the foreground.

```powershell
cargo run --locked --manifest-path web-package/Cargo.toml
cargo run --locked --manifest-path web-package/Cargo.toml --example preview
```

Open [http://127.0.0.1:8080/](http://127.0.0.1:8080/) on the same machine.
Use that exact address because the server validates the Host header. Press
Ctrl+C to stop the server before rebuilding or replacing assets.

The package uses release optimizations for the WASM app and its renderer.
Ship `Inter-LICENSE.txt` alongside `index.html`, `configurator.js` and
`configurator_bg.wasm`. The app embeds Inter Regular as a fallback for
keyboard symbols absent from Roboto. The unmodified font and its SIL Open
Font License come from `compost-ui-cosmic-text` 0.1.0, under `fonts/`.
To check an existing package without starting a server, set
`DITTOKEYS_BUNDLE` to the firmware build directory used to package it.
This developer test uses Node.js 20+ to instantiate the module with its
generated bindings and check all three embedded firmware images and the VIA
definition. It does not start the UI or contact a keyboard.

```powershell
cargo test --offline --locked --manifest-path web-package/Cargo.toml --test browser packaged_configurator -- --ignored --nocapture
```

### Display smoke test

After packaging, use Node.js 22+ and a local Chromium browser to render
the app at 100% and 150%. The test defaults to Microsoft Edge on Windows.
For other installations set `DITTOKEYS_CHROMIUM` to the browser executable.

```powershell
cargo test --offline --locked --manifest-path web-package/Cargo.toml --test display -- --ignored --nocapture
```

The test starts a temporary loopback server and a headless browser with a
fresh profile. It blocks external page requests and device permissions,
checks the canvas dimensions and arrow glyphs, clicks AltGr, and saves
`target/web-display-*.png`. It closes the server and browser on exit.

## Optional browser compiler

Prepare the [32-bit Linux guest](../docs/build-guest/README.md) separately.
Choose a new image ID for each revision. Set it before both commands above.
Give the packager the path to the completed image, for example

```powershell
$env:DITTOKEYS_WEB_IMAGE = "ditto-r1"
$env:DITTOKEYS_WEB_DISK = "D:\release\ditto-r1.ext2"
cargo run --offline --locked --manifest-path web-package/Cargo.toml
cargo run --offline --locked --manifest-path web-package/Cargo.toml --example preview
```

The packager reads the ext2 superblock, guest architecture, six-build warmup
revision and mount points directly from the disk. Use a trusted release
image. These checks do not authenticate its contents or boot a VM. The
packager copies the checked image to `target/web/ditto-r1.ext2`. Reusing an
existing destination requires identical bytes so a browser's saved
IndexedDB overlay never silently changes base disks. If you already placed
the file in `target/web`, omit `DITTOKEYS_WEB_DISK`. The check still runs.
The ID accepts ASCII letters, digits, hyphens and underscores.
Omit both variables to preview without the compiler.
The loader imports CheerpX from its CDN on demand.

### Disk checks

Run the production image check before packaging.

```powershell
cargo test --offline --locked --manifest-path web-package/Cargo.toml --bin web-package prepared_image -- --ignored
```

For an independent ext2 reader and copy test, use the three `image.gz` files
from the pinned e2fsprogs fixtures [r_min_itable](https://github.com/tytso/e2fsprogs/tree/76b5934a82daa43cd54125c7f31c66139c49bd3c/tests/r_min_itable),
[d_rdump_safe](https://github.com/tytso/e2fsprogs/tree/76b5934a82daa43cd54125c7f31c66139c49bd3c/tests/d_rdump_safe)
and [f_bbinode](https://github.com/tytso/e2fsprogs/tree/76b5934a82daa43cd54125c7f31c66139c49bd3c/tests/f_bbinode).
Decompress each to a regular file named for its directory with an `.ext2`
extension. Treat the files as test bytes only. Do not mount them or extract
their filesystem contents. Point `DITTOKEYS_EXT2_FIXTURES` at the directory
holding these three files and run

```powershell
cargo test --offline --locked --manifest-path web-package/Cargo.toml --bin web-package upstream_filesystems -- --ignored
```

## Scope and tests

To exercise the actual Web Serial and WebHID Rust modules against simulated
devices, use Node.js 20+, the `wasm32-unknown-unknown` target and cached Cargo
dependencies. From the repository root run

```powershell
cargo test --locked --offline --manifest-path web-package/Cargo.toml --test browser -- --nocapture
```

The test substitutes both browser APIs in Node, including streams, composite
HID devices and permission failures. It checks reply fragmentation, timeouts
and cleanup without opening hardware or using the network. A real browser's
permission prompts, USB drivers and hardware timing remain untested.

The server opens only `index.html`, `configurator.js`,
`configurator_bg.wasm` and the explicitly selected image. It rejects symlinks
and Windows reparse points in those files and the output directories. Use
a trusted local checkout and trusted build inputs. Other local processes can
read the preview. Avoid putting secrets in the guest.

Responses include COOP and COEP for cross-origin isolation, the WebAssembly
MIME type, HEAD support and single HTTP byte ranges. Unsupported ranges
return 416. No files are uploaded or modified by the preview.

Run `cargo test --locked --manifest-path web-package/Cargo.toml --example preview`
to check the allowlist, isolation headers, symlinks, ranges and one temporary
loopback connection. The socket test requires local networking permission.

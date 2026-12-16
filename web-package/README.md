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

## Optional browser compiler

Prepare the [32-bit Linux guest](../docs/build-guest/README.md) separately.
Choose a new image ID for each revision. Set it before both commands above
and put the corresponding file in `target/web` before starting the server.
For example, `$env:DITTOKEYS_WEB_IMAGE = "ditto-r1"` selects
`target/web/ditto-r1.ext2`. The ID accepts ASCII letters, digits,
hyphens and underscores. Omit the variable to preview without the compiler.
The loader imports CheerpX from its CDN on demand.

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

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
Ship the four `*-LICENSE.txt` files alongside `index.html`, `dittoKEYS.png`,
`configurator.js` and `configurator_bg.wasm`. The app embeds Roboto Flex for
its text, JetBrains Mono for keys, Source Code Pro for source code, and the few
symbols of Inter that
keys need and Roboto Flex lacks. All are under the SIL Open Font License.
To check an existing package without starting a server, set
`DITTOKEYS_BUNDLE` to the firmware build directory used to package it.
This developer test uses Node.js 20+ to instantiate the module with its
generated bindings and check all three embedded firmware images and the VIA
definition. It does not start the UI or contact a keyboard.

```powershell
cargo test --offline --locked --manifest-path web-package/Cargo.toml --test browser packaged_configurator -- --ignored --nocapture
```

## Publishing

The Firebase project is `isycat` and the Hosting site is `dittokeys`.
Set the Hover CNAME for `dittokeys.isy.cat` to `dittokeys.web.app`.
Use the [Firebase origin](https://dittokeys.web.app/) to check a release
independently of custom DNS and certificate provisioning.

1. Set `DITTOKEYS_BUNDLE` to the completed build-check directory. Leave
   `DITTOKEYS_WEB_IMAGE` and `DITTOKEYS_WEB_DISK` unset for the standard site.
   Build the web package and run the package and display tests on that build.
2. Create a [Hosting version](https://firebase.google.com/docs/hosting/api-deploy)
   for `sites/dittokeys`. Include only `index.html`, `dittoKEYS.png`, `configurator.js`,
   `configurator_bg.wasm` and the four `*-LICENSE.txt` files from `target/web/`.
   A previous build can leave a private development disk in that directory.
3. Use the preview's isolation headers on every path. Set
   `Cross-Origin-Opener-Policy: same-origin`, `Cross-Origin-Embedder-Policy: require-corp`,
   `Cross-Origin-Resource-Policy: same-origin`, `X-Content-Type-Options: nosniff`
   and `Cache-Control: no-cache`. Serve WASM as `application/wasm`.
4. Compare the active file hashes with the uploaded gzip streams, then
   release the version with the source commit in its message. Fetch the
   root page and its assets over HTTPS. Verify the headers and
   compare the decompressed bytes with the tested package on both domains.

## Display smoke test

After packaging, use Node.js 22+ and a local Chromium browser to render
the app at 100% and 150%. The test defaults to Microsoft Edge on Windows.
For other installations set `DITTOKEYS_CHROMIUM` to the browser executable.

```powershell
cargo test --offline --locked --manifest-path web-package/Cargo.toml --test display browser_display -- --ignored --nocapture
```

The test starts a temporary loopback server and a headless browser with a
fresh profile. It blocks external page requests and device permissions,
checks the canvas dimensions, arrow glyphs and AltGr legends at 1280 × 900
and 660 × 840, and saves `target/web-display-*.png`. The narrow checks
also select A, switch layers and open Typing with pointer input. At both
widths the test checks navigation icons and labels, selects Pause tap dance
and verifies that hovering Navigation remaps highlights the full label.
The test closes the server and browser on exit.

### Browser performance replay

Use the same setup on an idle machine. Set `DITTOKEYS_BENCH_SCALE` to
`1` (default) or `1.5`. Each run exercises both motion preferences and
records the tested WASM SHA-256, browser version, and raw millisecond samples
in `target/web-performance-100.json` or `target/web-performance-150.json`.

```powershell
cargo test --offline --locked --manifest-path web-package/Cargo.toml --test display browser_performance -- --ignored --nocapture
```

After warming up, the replay measures pointer release and wheel delivery to
the next WebGPU submission. It verifies the selected page and scroll position
from screenshots outside those intervals. It sets Horizontal rainbow and
brightness using the editor, checks the A key for motion, then toggles the
preview and checks again. Reduced motion should start paused. The test
measures submission and browser animation-frame intervals. A separate
diagnostic samples canvas acquisition and WebGPU completion callbacks.

The default harness requests SwiftShader for software rendering. To test
hardware acceleration, set `DITTOKEYS_BENCH_GPU=1`. This omits all graphics
flags and uses browser defaults. The harness records the adapter used to
configure the application's canvas and fails if a non-fallback adapter
cannot be verified. GPU results use the filename prefix
`target/web-performance-gpu-`.

For a before/after comparison, copy the four packaged files to
`target/web-benchmark-baseline/` before rebuilding. Set
`DITTOKEYS_BENCH_BASELINE=1` to test that copy, or `0` for `target/web/`.
Baseline reports add `baseline-` after `web-performance-`. For example,
to compare both builds on a hardware adapter in PowerShell, run

```powershell
$env:DITTOKEYS_BENCH_GPU = "1"
foreach ($build in "1", "0") {
    $env:DITTOKEYS_BENCH_BASELINE = $build
    foreach ($scale in "1", "1.5") {
        $env:DITTOKEYS_BENCH_SCALE = $scale
        cargo test --offline --locked --manifest-path web-package/Cargo.toml --test display browser_performance -- --ignored --nocapture
    }
}
```

Browser scheduling and queued GPU work affect these numbers. Submission
intervals do not measure physical display latency or count distinct images.

## Preview site

Every push to `main` builds the verified firmware and this package, then
publishes them with [`deploy.mjs`](deploy.mjs) to the Firebase Hosting site
named in the Actions variable `PREVIEW_SITE`. The
[workflow](../.github/workflows/preview.yaml) signs in to Google without a
stored key. Google accepts only pushes to `main` from that workflow, never pull
requests or forks. The preview has its own address, so its saved recovery
records and device permissions stay apart from the live site. It can still
flash a real keyboard.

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
devices, use Node.js 20+, the `wasm32-unknown-unknown` and `thumbv7em-none-eabihf` targets and cached Cargo
dependencies. From the repository root run

```powershell
cargo test --locked --offline --manifest-path web-package/Cargo.toml --test browser -- --nocapture
```

The test substitutes both browser APIs in Node, including streams, composite
HID devices and permission failures. It checks reply fragmentation, timeouts
and cleanup without opening hardware or using the network. A real browser's
permission prompts, USB drivers and hardware timing remain untested.

The Web Serial test runs install and restore against an in-memory CTRL.
Each action opens a fresh chooser for review and reopens its selected port
for confirmation. The production WASM transport sends the compiled SRAM
helpers and receives fragmented replies. The peer models the mailbox
commands without executing ARM instructions. It compares all 256 KiB after
each session and checks that the reset vector page is programmed last.

The server opens only `index.html`, `dittoKEYS.png`, `configurator.js`,
`configurator_bg.wasm`, the listed font licenses and the explicitly selected image. It rejects symlinks
and Windows reparse points in those files and the output directories. Use
a trusted local checkout and trusted build inputs. Other local processes can
read the preview. Avoid putting secrets in the guest.

Responses include COOP and COEP for cross-origin isolation, the WebAssembly
MIME type, HEAD support and single HTTP byte ranges. Unsupported ranges
return 416. No files are uploaded or modified by the preview.

Run `cargo test --locked --manifest-path web-package/Cargo.toml --example preview`
to check the allowlist, isolation headers, symlinks, ranges and one temporary
loopback connection. The socket test requires local networking permission.

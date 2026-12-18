# Assemble the Linux build kit from release archives

`guest-base` prepares `kit.tar` and a matching standalone Linux `assemble`
executable for the [Linux image builder](../../docs/build-guest/README.md#provision-and-warm).
It runs on a trusted release checkout, including Windows. It verifies
input hashes, reads Debian package payloads, selects the runtime and GNU
linker, cross-links the project's Linux workers, checks their ELF imports,
assembles the stock Rust sysroot and stages the vendored firmware workspace.
It never invokes a Debian maintainer script, a Rust installer or any of
the binaries in the downloaded archives.

The Linux release builder needs no system Rust toolchain. The assembler
is a static position-independent executable. The worker inside the kit
uses the guest's own Cargo and rustc. The builder still needs a compatible
kernel and standard Linux release tools for isolated warmup, ext2 packing
and a real boot test before distribution. The desktop kit
also needs [QEMU and a kernel](../../build-vm/README.md).

## Release workstation

Use stock Cargo and rustc with the Linux target standard libraries and
host `rust-lld`. Use the same compiler release for the worker and guest.
Have the Cargo dependencies cached for the release checkout and this
standalone crate. Windows uses the system libarchive `tar.exe`. Linux
uses `bsdtar` with xz support. Use a fresh directory per build and allow
several GiB for inputs, temporary files, RAM and the uncompressed kit.

```powershell
cargo build --locked --offline --release --manifest-path build-guest/debian/Cargo.toml
$tool = (Resolve-Path build-guest/debian/target/release/guest-base.exe).Path
```

## Authenticate and cache release inputs

Acquire metadata through an authenticated release process. The CLI
expects independently trusted SHA-256 digests as inputs. It does not
establish trust in arbitrary manifests or download files.

1. Verify [Debian Bookworm InRelease](https://deb.debian.org/debian/dists/bookworm/InRelease)
   using a trusted Debian archive keyring. For example, run
   `gpgv --keyring /usr/share/keyrings/debian-archive-keyring.gpg InRelease`.
   Select `main/binary-amd64/Packages.xz` for desktop x86-64 or
   `main/binary-i386/Packages.xz` for web. Verify the compressed SHA-256
   from the signed metadata and decompress to `Packages` in a dedicated
   cache per architecture. Pass the signed SHA-256 for the **uncompressed**
   `Packages` file to this tool. Retain the signed metadata with the cache.
2. Verify the official [Rust channel manifest](https://static.rust-lang.org/dist/channel-rust-1.100.1.toml)
   with its [detached signature](https://static.rust-lang.org/dist/channel-rust-1.100.1.toml.asc)
   and [Rust release signing key](https://forge.rust-lang.org/infra/other-installation-methods.html).
   For example, run `gpgv --keyring /path/to/trusted-rust-key.gpg channel-rust-1.100.1.toml.asc channel-rust-1.100.1.toml`.
   Record the SHA-256 of the verified manifest.
3. Use the listing commands below. Each outputs SHA-256 and filename or URL
   for the exact artifacts needed. Fetch the Debian paths relative to
   `https://deb.debian.org/debian/` into the architecture cache, retaining
   only each basename. Save the four Rust archives beside the Rust manifest.
   The ARM standard library is common to both kits. Use original archives
   without unpacking them. Retain these inputs so rebuilding does not
   depend on a changing mirror.

The following values identify a tested input set using Debian's
2026-07-11 Bookworm metadata and Rust 1.100.1. A newer Debian index
requires an independently authenticated replacement hash.

```powershell
$manifest = 'target/linux-rust/channel-rust-1.100.1.toml'
$rust = '5b7037aed7436905b9c8ebc5af92554df9e045408a294a8f08f216ff7687d273'
$web = '733538cf9b9891118dbdf33d61366e9d5e6263e9e2bb37fc608badc3edd7a035'
$desktop = '515e692f2c4121c6fcec444ef100cc18f79a991910615f3a88c8b7becfc94d2f'

& $tool web-i686 target/debian-web $web
& $tool rust web-i686 $manifest $rust
& $tool desktop-x86_64 target/debian-guest $desktop
& $tool rust desktop-x86_64 $manifest $rust
```

## Offline assembly

```powershell
& $tool kit web-i686 target/debian-web $web $manifest $rust target/debian-web/release1
& $tool kit desktop-x86_64 target/debian-guest $desktop $manifest $rust target/debian-guest/release1
Get-Content target/debian-web/release1/SHA256SUMS, target/debian-guest/release1/SHA256SUMS
```

Transfer `assemble`, `kit.tar` and `SHA256SUMS` from the chosen output
directory to a disposable Linux builder. Verify the checksum list
against the trusted workstation before using it. The web assembler is
i686 and needs a kernel that supports 32-bit x86 executables. Extract
into a fresh directory as root inside the isolated builder to preserve
ownership and modes.

```sh
sha256sum --check SHA256SUMS
chmod 755 assemble
mkdir kit
tar --numeric-owner -xf kit.tar -C kit
./assemble provision web-i686 kit guest-root
```

Use the matching kind for desktop. Continue with the
[warm and pack steps](../../docs/build-guest/README.md#provision-and-warm).
Use `./assemble pack` for the final pack command. The packer invokes
`/usr/bin/tar`, `/usr/sbin/mke2fs` and `/usr/sbin/e2fsck` in the builder.
The kit already supplies `base/`, `rust/`, `workspace/`, `ditto-build` and
the desktop-only `ditto-init`. Keep the Linux `assemble` executable outside
the kit.

To inspect individual phases, append a new output archive name to either
Debian listing command to create a runtime tar. An optional following new
directory also builds the workers. Append the runtime archive path and
a new toolchain archive name to the corresponding Rust listing command
to validate and package the sysroot independently.

The package selection targets Bookworm's GCC 12 linker and Rust-only
firmware build scripts. It omits the general C development environment,
package database, maintainers' scripts, network setup and service manager.
Review the selected licenses and required source distributions before
redistribution. The architecture and ELF checks cover direct library names
and executable format. Real guest builds must still establish dynamic
loading, CPU compatibility, mount behavior and performance. AArch64 has
an architecture mapping but has not been exercised with release inputs.

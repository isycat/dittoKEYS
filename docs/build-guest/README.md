# Assemble the Linux compiler disks

These are release-builder instructions. The desktop and web apps consume the finished images. End users need no packaging tools. Work in a disposable, isolated Linux builder with network access disabled and no host mounts, secrets, or editor projects. Use a reviewed release checkout and a prefilled Cargo registry cache for its lockfile.

The packager runs no package manager and downloads nothing. It needs a prepared Linux base, stock Rust distribution and Linux packaging tools. A Windows host can stage the firmware workspace and run the architecture and capacity tests. Provisioning, warming and ext2 creation require Linux.

| Kind | Linux host toolchain and worker | Disk filename |
| --- | --- | --- |
| `desktop-x86_64` | `x86_64-unknown-linux-gnu` | `root.raw` |
| `desktop-aarch64` | `aarch64-unknown-linux-gnu` | `root.raw` |
| `web-i686` | `i686-unknown-linux-gnu` | A new name such as `ditto-r1.ext2` |

Use the target's own architecture in the builder VM. A cross-compiled worker does not change the architecture of Cargo, rustc or the programs that Cargo runs during a build.

## Check a release workspace offline

Run this optional check on a trusted release checkout with the ARM target installed. It works on Windows as well as Linux. Choose a new output directory.

```sh
cargo run --offline --locked --manifest-path build-guest/Cargo.toml --bin assemble -- qualify target/guest-check
```

The command stages the checked-out firmware, vendors its locked dependencies from the local cache and switches to an empty Cargo home for all six ARM builds. It uses the host's stock Cargo and rustc. It never accepts a project or source from the editor. For each of native and combined firmware it validates the initial application, changes the Game mode substitution key in the disposable copy and restores it. Both edits receive the same backdated timestamp. The check fails if the edited bytes are unchanged or the restored bytes differ. It prints per-build seconds and application sizes. These timings describe the host compiler. Use the finished disk to measure VM or browser latency.

The staged library reads a dedicated edit revision through Rust's `option_env!`. The guest increments the revision for each request so Cargo can detect source changes even when the filesystem reports the same modification time. This affects the staged application only. A missing or malformed revision stops the build. Keep the warm disk and its Cargo cache together.

## Prepare inputs

Record the release commit, exact base and toolchain digests, Cargo lockfile, compiler version, GNU tar and e2fsprogs versions, mke2fs configuration and release timestamp. Reuse those inputs for a rebuild. A complete kit is a directory containing the following entries.

- `base/` holds a minimal extracted Linux filesystem on a single filesystem, with no mounted devices or special files. Include the dynamic loader, required shared libraries, `/usr/bin/cc`, `/usr/bin/ld`, C runtime objects and libc development files for the GNU host linker. Leave `/work`, `/opt/rust` and `/usr/bin/ditto-build` absent. Keep `/dev`, `/proc`, `/sys`, `/run` and `/tmp` empty and omit credentials and machine state.
- Desktop bases also need util-linux `/usr/bin/mount` and an unused `/sbin/init` path. The external Linux kernel must boot the root ext2 filesystem read-only, mount devtmpfs automatically and include virtio PCI, block and console, procfs, sysfs, tmpfs, overlayfs and their dependencies. Build these into the kernel so PID 1 does not need to load modules.
- `rust/` holds the output of the toolchain command below. Supply a verified stock Linux Rust sysroot for the guest architecture with the `thumbv7em-none-eabihf` standard library. The sysroot is the directory reported by `rustc --print sysroot` in the matching release builder. Keep it outside the kit.
- `ditto-build` is the release worker for this Linux architecture. Desktop kits also contain `ditto-init`. Keep the assembler outside the kit.
- `workspace/` is the clean output of the stage command below. It contains the firmware crates, a pruned lockfile, a vendored registry and project-local offline Cargo configuration. Never include an existing build target directory.

Run the following from the release checkout inside the builder. Here the kit directory already contains `base/`. Choose a fresh output directory for each build. Set `kind` to the guest architecture above.

```sh
cargo build --locked --offline --release --manifest-path build-guest/Cargo.toml --bins
tools="$PWD/build-guest/target/release"
kind=web-i686
"$tools/assemble" toolchain "$kind" "$(rustc --print sysroot)" "$PWD/kit/rust"
"$tools/assemble" stage "$PWD/kit/workspace"
cp "$tools/build-guest" kit/ditto-build
cp "$tools/ditto-init" kit/ditto-init  # desktop only
```

The toolchain command reads Rust installer v3 component manifests. It selects Cargo, the compiler, linker and runtime, bundled notices and libraries for exactly the guest and firmware targets. It checks executable architectures and required library archives before creating the destination. It does not run installers or binaries from the sysroot. Use trusted source distributions and verify their digests separately. A Windows sysroot with Linux targets lacks the Linux host compiler and cannot supply a full kit.

Staging copies a fixed set of release inputs and removes the UI dependency graph. It verifies that every retained package identity, version, source and checksum came from the release lockfile. [Cargo vendor](https://doc.rust-lang.org/cargo/commands/cargo-vendor.html) runs frozen with versioned directories. A missing crate fails the build offline. The guest receives no copy of the builder's Cargo home.

To check the library selection alone on a development machine with all three installed targets (`i686-unknown-linux-gnu`, `x86_64-unknown-linux-gnu` and `thumbv7em-none-eabihf`), set `DITTOKEYS_TEST_SYSROOT` to the sysroot directory and run `cargo test --locked --offline --manifest-path build-guest/Cargo.toml --bin assemble stock_libraries -- --ignored --nocapture`. This check never creates a kit.

## Provision and warm

The provision and pack commands run as root inside the disposable Linux builder to preserve Linux ownership. The new image tree must be outside the kit. Use the same `kind` throughout.

```sh
"$tools/assemble" provision "$kind" kit guest-root
```

Provisioning installs the worker, toolchain and staged workspace under their final paths and gives UID/GID 1000 ownership of `/work`. It validates the architecture of the executables. Use a fresh release tree if an input changes.

Run `/usr/bin/ditto-build --warm` as 1000:1000 inside the prepared filesystem in the isolated builder. The following example assumes a disposable builder with its own virtual devices. The VM supplies isolation. A chroot alone cannot isolate build scripts.

```sh
set -eu
mount -t proc proc guest-root/proc
trap 'umount guest-root/proc' EXIT
mount -t devtmpfs devtmpfs guest-root/dev
trap 'umount guest-root/dev; umount guest-root/proc' EXIT
chroot --userspec=1000:1000 --groups=1000 guest-root /usr/bin/ditto-build --warm
umount guest-root/dev
umount guest-root/proc
trap - EXIT
```

Warmup runs the same six builds and edit checks in the worker's offline build environment. It writes `/work/.ditto-prepared` only after success. Keep the Cargo cache, revision file and compiled artifacts at their original paths. Review the image contents for credentials and unrelated files before packaging.

The i686 marker includes the browser protocol version. Both packagers reject an earlier worker that cannot echo build IDs. Rebuild and warm a fresh disk with the matching worker, then assign a new image name. Retain the original marker on older images.

## Pack and verify

Use GNU tar and a version of [mke2fs](https://man7.org/linux/man-pages/man8/mke2fs.8.html) built with libarchive support for `-d -`. Set `SOURCE_DATE_EPOCH` to the recorded release timestamp in seconds. A new output file is required.

```sh
export SOURCE_DATE_EPOCH="$(git log -1 --format=%ct)"
"$tools/assemble" pack web-i686 guest-root ditto-r1.ext2
# For a separately prepared desktop root use its corresponding kind
# "$tools/assemble" pack desktop-x86_64 guest-root root.raw
```

The packager checks the warm marker, final ELF, writable workspace, architecture, expected files and empty mount points. It sorts archive paths, normalizes archive timestamps and fixes filesystem identifiers, directory hash seed, inode sizing and block size. It uses a fresh regular file and runs read-only `e2fsck`. Discard any output from a failed run. Rebuild independently and compare SHA-256 digests before claiming byte reproducibility. Cargo caches, the base distribution and tooling can introduce differing bytes.

For browsers, the [CheerpX image guide](https://cheerpx.io/docs/guides/custom-images) requires 32-bit x86 and documents a 2 GB maximum. The packager rejects oversized browser disks. Set `DITTOKEYS_WEB_IMAGE=ditto-r1` when building the web app. Put `ditto-r1.ext2` beside its generated JavaScript and serve it with byte ranges, COOP and COEP. Version the filename for every new image so IndexedDB overlays are never shared across revisions.

For desktops, include the disk in the [QEMU runtime bundle](../../build-vm/README.md). The Rust init process mounts volatile writable storage, locates the named virtio serial port, grants the worker access and drops to UID/GID 1000. Boot and test the exact packaged kernel and disk before capturing any accelerator-specific resume stream. The assembler does not create QEMU snapshots or package QEMU.

Before distribution, boot each image, perform successive native and combined builds through the configurator, validate the resulting firmware, measure startup and edit latency on each backend and verify an offline reboot. Local cross-checks and filesystem validation do not establish guest compatibility or build latency.

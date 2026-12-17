# Desktop build VM

This library starts a dedicated full-system QEMU process from an application-owned directory. It has no host compiler fallback. The repository currently ships the launcher and tests only. A complete distribution needs a trusted QEMU runtime, Linux guest and matching saved state.

## Installation layout

| Bundle entry | Contents |
| --- | --- |
| `qemu-system-x86_64` or `qemu-system-aarch64` | Native full-system emulator and its runtime libraries. On Windows the executable ends in `.exe`. Linux needs QEMU with seccomp support. |
| `firmware/` | Matching machine firmware and QEMU data files |
| `kernel` | Direct-boot Linux kernel for the native architecture |
| `root.raw` | Read-only filesystem image on `/dev/vda`, no partition table |
| `resume-whpx.bin`, `resume-kvm.bin`, `resume-hvf.bin`, `resume-tcg.bin` | Optional QEMU migration streams, one per supported accelerator |

Use the installer's authenticated, access-controlled bundle directory. The launcher checks required files for presence and rejects empty files and symlinked assets. It cannot authenticate QEMU or detect an installer compromise. Never select this directory using project input.

The guest needs built-in virtio PCI, block, console and root filesystem support. Its init process must provide writable temporary directories in RAM, the prepared Cargo workspace, and the `/dev/virtio-ports/ditto.build` link before launching [build-guest](../build-guest). Disable guest diagnostics on this port. Keep build inputs and outputs on the framed stream. The VM has no network interface, host directory mount, monitor, display or writable disk.

Prepare saved states with the identical emulator version, machine, CPU, accelerator, root image and device layout. Capture a clean guest **before** its initial readiness message, with no pending host input. QEMU restores the matching stream using [incoming file migration](https://www.qemu.org/docs/master/system/invocation.html). Absent streams use direct kernel boot. A production package should test resume and startup times on every supported backend.

## Host API

The Windows packager calls `Vm::launch_software` to test TCG even when
hardware acceleration works. It uses the same VM assets and isolation
settings as the automatic fallback, with its own startup deadline.

`Vm::launch(directory, timeout)` first tries WHPX on Windows, KVM on Linux or HVF on macOS, with half the startup budget. A failed startup can use the remaining budget for TCG. Read `backend()` and `resumed()` for the successful launch. Use `exchange(&request, timeout)` on a worker thread. Keep one VM warm for repeated builds of the same project and discard it when switching projects.

The guest sends `DKVM1\n` once. Each request and reply is a little-endian 32-bit length followed by at most 8 MiB of opaque bytes. There is one outstanding request. Treat all guest output as untrusted, including firmware and diagnostic messages. An I/O failure or response timeout discards the VM. Requests are never automatically replayed. Explicit `shutdown()` and normal Rust drop terminate and reap the child. Abrupt termination of the host process bypasses Rust drop.

`cargo test --locked --manifest-path build-vm/Cargo.toml` tests framing, arguments, startup, fallback and cleanup using a controlled Rust subprocess. These tests do not boot QEMU, measure compile latency or establish physical host isolation.

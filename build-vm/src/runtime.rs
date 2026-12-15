use crate::{Backend, Error};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Architecture {
    X86,
    Arm,
}

pub(crate) struct Runtime {
    dir: PathBuf,
    exe: PathBuf,
    arch: Architecture,
}

fn asset(path: &Path, optional: bool) -> Result<bool, Error> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() > 0 => Ok(true),
        Ok(_) => Err(Error::InvalidAsset(path.to_owned())),
        Err(e) if e.kind() == io::ErrorKind::NotFound && optional => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(Error::Missing(path.to_owned())),
        Err(e) => Err(e.into()),
    }
}

impl Runtime {
    /// Only application-owned files from the installation directory are
    /// trusted. Project paths, guest output and PATH are never consulted.
    pub(crate) fn open(path: &Path) -> Result<Self, Error> {
        let (arch, name) = match env::consts::ARCH {
            "x86_64" => (Architecture::X86, "qemu-system-x86_64"),
            "aarch64" => (Architecture::Arm, "qemu-system-aarch64"),
            _ => return Err(Error::Unsupported),
        };
        let dir = path.canonicalize().map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                Error::Missing(path.into())
            } else {
                e.into()
            }
        })?;
        let exe = dir.join(format!("{name}{}", env::consts::EXE_SUFFIX));
        asset(&exe, false)?;
        asset(&dir.join("kernel"), false)?;
        asset(&dir.join("root.raw"), false)?;
        let firmware = dir.join("firmware");
        match fs::symlink_metadata(&firmware) {
            Ok(meta) if meta.is_dir() => (),
            Ok(_) => return Err(Error::InvalidAsset(firmware)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Error::Missing(firmware)),
            Err(e) => return Err(e.into()),
        }
        Ok(Self { dir, exe, arch })
    }

    pub(crate) fn command(&self, backend: Backend) -> Result<(Command, bool), Error> {
        let mut cmd = Command::new(&self.exe);
        cmd.current_dir(&self.dir)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            if let Some(root) = env::var_os("SystemRoot") {
                cmd.env("SystemRoot", root);
            }
        }
        // Use fixed relative file names. QEMU parses commas, colons and
        // protocol prefixes in several options even without a shell.
        cmd.args([
            "-no-user-config",
            "-nodefaults",
            "-no-reboot",
            "-L",
            "firmware",
            "-accel",
            backend.name(),
            "-m",
            "2048",
            "-smp",
            "2",
            "-display",
            "none",
            "-monitor",
            "none",
            "-serial",
            "none",
            "-parallel",
            "none",
            "-nic",
            "none",
            "-kernel",
            "kernel",
            "-append",
            "root=/dev/vda rootwait ro console=null",
            "-drive",
            "file=root.raw,if=none,id=root,format=raw,readonly=on",
            "-device",
            "virtio-blk-pci,drive=root",
            "-chardev",
            "stdio,id=link,signal=off,mux=off",
            "-device",
            "virtio-serial-pci",
            "-device",
            "virtserialport,chardev=link,name=ditto.build",
        ]);
        match self.arch {
            Architecture::X86 => cmd.args(["-machine", "q35"]),
            Architecture::Arm => cmd.args([
                "-machine",
                "virt",
                "-cpu",
                if backend == Backend::Tcg {
                    "cortex-a72"
                } else {
                    "host"
                },
            ]),
        };
        #[cfg(target_os = "linux")]
        cmd.args([
            "-sandbox",
            "on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny",
        ]);
        // Snapshots are trusted, accelerator-specific migration streams.
        // The guest's writable state is in RAM only.
        let name = format!("resume-{}.bin", backend.name());
        let resumed = asset(&self.dir.join(&name), true)?;
        if resumed {
            cmd.arg("-incoming").arg(format!("file:{name}"));
        }
        Ok((cmd, resumed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_machine_and_cpu_selection_do_not_expose_host_files() {
        for arch in [Architecture::Arm, Architecture::X86] {
            for backend in [Backend::Whpx, Backend::Kvm, Backend::Hvf, Backend::Tcg] {
                let runtime = Runtime {
                    dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src"),
                    exe: "unused".into(),
                    arch,
                };
                let (command, resumed) = runtime.command(backend).unwrap();
                assert!(!resumed);
                let args: Vec<_> = command
                    .get_args()
                    .map(|arg| arg.to_str().unwrap())
                    .collect();
                let pair = |flag: &str, value: &str| args.windows(2).any(|p| p == [flag, value]);
                assert!(pair("-accel", backend.name()));
                assert!(pair(
                    "-machine",
                    if arch == Architecture::Arm {
                        "virt"
                    } else {
                        "q35"
                    }
                ));
                if arch == Architecture::Arm {
                    assert!(pair(
                        "-cpu",
                        if backend == Backend::Tcg {
                            "cortex-a72"
                        } else {
                            "host"
                        }
                    ));
                }
                assert!(args.contains(&"-nodefaults") && args.contains(&"-no-user-config"));
                for forbidden in [
                    "-netdev",
                    "-net",
                    "-virtfs",
                    "-fsdev",
                    "-qmp",
                    "-vnc",
                    "-spice",
                    "-usb",
                    "-incoming",
                ] {
                    assert!(!args.contains(&forbidden));
                }
            }
        }
    }
}

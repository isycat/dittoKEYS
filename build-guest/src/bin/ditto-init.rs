//! PID 1 for the read-only desktop guest. The browser provides its own mounts.
#![forbid(unsafe_code)]

#[cfg(target_os = "linux")]
fn main() -> std::io::Result<()> {
    use std::{
        fs, io,
        os::unix::{
            fs::{FileTypeExt, PermissionsExt, chown, symlink},
            process::CommandExt,
        },
        path::Path,
        process::Command,
        thread,
        time::Duration,
    };
    if std::process::id() != 1 || !Path::new("/work/.ditto-prepared").is_file() {
        return Err(io::Error::other(
            "requires a prepared desktop guest and PID 1",
        ));
    }
    let mount = |kind: &str, target: &str, options: &str| -> io::Result<()> {
        let status = Command::new("/usr/bin/mount")
            .env_clear()
            .args(["-n", "-i", "-t", kind, "-o", options, kind, target])
            .status()?;
        if !status.success() {
            return Err(io::Error::other(format!("failed to mount {target}")));
        }
        Ok(())
    };
    mount("proc", "/proc", "nosuid,nodev,noexec")?;
    mount("sysfs", "/sys", "ro,nosuid,nodev,noexec")?;
    mount("tmpfs", "/tmp", "mode=1777,size=256M,nodev,nosuid")?;
    mount("tmpfs", "/run", "mode=0755,size=512M,nodev,nosuid")?;
    fs::create_dir("/run/upper")?;
    fs::create_dir("/run/overlay")?;
    // Use a distinct lower path so the overlay never depends on resolving
    // /work through itself. The unprivileged user sees the original ownership.
    fs::create_dir("/run/lower")?;
    if !Command::new("/usr/bin/mount")
        .env_clear()
        .args(["-n", "-i", "--bind", "/work", "/run/lower"])
        .status()?
        .success()
    {
        return Err(io::Error::other("failed to bind read-only workspace"));
    }
    chown("/run/upper", Some(1000), Some(1000))?;
    mount(
        "overlay",
        "/work",
        "lowerdir=/run/lower,upperdir=/run/upper,workdir=/run/overlay,nodev,nosuid",
    )?;
    // devtmpfs is mounted by the kernel. Locate the named serial port
    // without depending on udev, interface numbering or a login shell.
    for _ in 0..250 {
        if let Ok(ports) = fs::read_dir("/sys/class/virtio-ports") {
            for entry in ports {
                let entry = entry?;
                let name = fs::read_to_string(entry.path().join("name")).unwrap_or_default();
                if name.trim() != "ditto.build" {
                    continue;
                }
                let device = Path::new("/dev").join(entry.file_name());
                if !fs::symlink_metadata(&device).is_ok_and(|m| m.file_type().is_char_device()) {
                    continue;
                }
                fs::set_permissions(&device, fs::Permissions::from_mode(0o600))?;
                chown(&device, Some(1000), Some(1000))?;
                fs::create_dir_all("/dev/virtio-ports")?;
                symlink(&device, "/dev/virtio-ports/ditto.build")?;
                return Err(Command::new("/usr/bin/ditto-build")
                    .env_clear()
                    .current_dir("/work")
                    .gid(1000)
                    .uid(1000)
                    .exec());
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    Err(io::Error::other("missing build port"))
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("This init process runs only inside the Linux desktop guest.");
    std::process::exit(1)
}

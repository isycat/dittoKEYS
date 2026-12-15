use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ditto-sysroot-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let fixture = Self(path);
        fixture.write("lib/rustlib/rust-installer-version", b"3\n");
        let host = Target::Web.triple();
        let mut header = [0; 20];
        header[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
        header[16] = 3;
        header[18] = 3;
        let lld = format!("lib/rustlib/{host}/bin/rust-lld");
        for path in ["bin/cargo", "bin/rustc", &lld] {
            fixture.write(path, &header);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(fixture.root().join(path), fs::Permissions::from_mode(0o755))
                    .unwrap();
            }
        }
        fixture.write("share/doc/cargo/LICENSE-MIT", b"license");
        fixture.write("lib/libLLVM.so.20", b"compiler");
        fixture.write(
            "lib/rustlib/manifest-cargo",
            b"file:bin/cargo\nfile:share/doc/cargo/LICENSE-MIT\nfile:share/man/man1/cargo.1\n",
        );
        fixture.write(
            &format!("lib/rustlib/manifest-rustc-{host}"),
            format!("file:bin/rustc\nfile:{lld}\nfile:lib/libLLVM.so.20\n").as_bytes(),
        );
        for triple in [host, ARM] {
            let mut manifest = String::new();
            for name in ["core", "alloc", "compiler_builtins", "std"] {
                if triple == ARM && name == "std" {
                    continue;
                }
                let path = format!("lib/rustlib/{triple}/lib/lib{name}-123.rlib");
                fixture.write(&path, b"!<arch>\ntest");
                manifest.push_str(&format!("file:{path}\n"));
            }
            fixture.write(
                &format!("lib/rustlib/manifest-rust-std-{triple}"),
                manifest.as_bytes(),
            );
        }
        fixture
    }
    fn root(&self) -> PathBuf {
        self.0.join("sysroot")
    }
    fn dest(&self) -> PathBuf {
        self.0.join("kit-rust")
    }
    fn write(&self, name: &str, bytes: &[u8]) {
        let path = self.root().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn stages_only_component_files_into_a_fresh_kit() {
    let f = Fixture::new();
    f.write("bin/private", b"unrelated");
    f.write("lib/rustlib/src/README", b"unrelated");
    assert!(prepare("web-i686", &f.root(), &f.root().join("nested")).is_err());
    prepare("web-i686", &f.root(), &f.dest()).unwrap();
    for path in [
        "bin/cargo",
        "bin/rustc",
        "lib/libLLVM.so.20",
        "share/doc/cargo/LICENSE-MIT",
        "lib/rustlib/thumbv7em-none-eabihf/lib/libcore-123.rlib",
    ] {
        assert_eq!(
            fs::read(f.dest().join(path)).unwrap(),
            fs::read(f.root().join(path)).unwrap()
        );
    }
    assert!(!f.dest().join("bin/private").exists());
    assert!(!f.dest().join("lib/rustlib/src").exists());
    assert!(prepare("web-i686", &f.root(), &f.dest()).is_err());
}

#[test]
fn rejects_malformed_incomplete_and_duplicate_manifests_before_copying() {
    let f = Fixture::new();
    for bad in [
        "file:../escape",
        "file:/absolute",
        "file:bin\\cargo",
        "file:C:/cargo",
        "dir:bin",
        "file:bin/cargo\nfile:bin/cargo",
        "file:bin/nonexistent",
    ] {
        f.write("lib/rustlib/manifest-cargo", bad.as_bytes());
        assert!(prepare("web-i686", &f.root(), &f.dest()).is_err());
        assert!(!f.dest().exists());
    }
}

#[test]
fn rejects_symlink_escape() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink as symlink_file;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file;
    let f = Fixture::new();
    let outside = f.0.join("external.so");
    fs::write(&outside, b"outside").unwrap();
    let link = f.root().join("lib/libLLVM.so.20");
    fs::remove_file(&link).unwrap();
    let result = symlink_file(outside, link);
    #[cfg(windows)]
    if result
        .as_ref()
        .is_err_and(|e| e.raw_os_error() == Some(1314))
    {
        return;
    }
    result.unwrap();
    assert!(prepare("web-i686", &f.root(), &f.dest()).is_err());
    assert!(!f.dest().exists());
}

#[test]
fn rejects_foreign_binaries_and_broken_arm_archives() {
    let f = Fixture::new();
    f.write("bin/rustc", &[0; 20]);
    assert!(prepare("web-i686", &f.root(), &f.dest()).is_err());
    let f = Fixture::new();
    f.write(
        "lib/rustlib/thumbv7em-none-eabihf/lib/libcore-123.rlib",
        b"malformed",
    );
    assert!(prepare("web-i686", &f.root(), &f.dest()).is_err());
    assert!(!f.dest().exists());
}

#[test]
#[ignore = "set DITTOKEYS_TEST_SYSROOT to a stock sysroot with i686 Linux, x86_64 Linux and ARM libraries"]
fn stock_libraries() {
    let root = PathBuf::from(std::env::var_os("DITTOKEYS_TEST_SYSROOT").unwrap())
        .canonicalize()
        .unwrap();
    for target in [Target::DesktopX86, Target::Web] {
        let mut files = Files::new();
        libraries(&root, target, &mut files).unwrap();
        println!("{} and {ARM}: {} files", target.triple(), files.len());
    }
}

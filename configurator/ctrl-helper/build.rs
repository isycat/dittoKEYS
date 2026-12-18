use std::{env, fs, path::PathBuf};

pub fn build(dir: &str) {
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed={dir}/main.rs");
    println!("cargo:rerun-if-changed={dir}/layout.x");
    for (name, read_only) in [("ctrl-read.bin", true), ("ctrl-write.bin", false)] {
        let out = output.join(name);
        let mut cmd = std::process::Command::new(env::var_os("RUSTC").unwrap());
        cmd.current_dir(dir);
        if read_only {
            cmd.args(["--cfg", "read_only"]);
        }
        let status = cmd
            .args([
                "--edition",
                "2024",
                "--target",
                "thumbv7em-none-eabihf",
                "-C",
                "panic=abort",
                "-C",
                "opt-level=s",
                "-C",
                "link-arg=-Tlayout.x",
                "-C",
                "link-arg=--oformat=binary",
                "main.rs",
                "-o",
            ])
            .arg(&out)
            .status()
            .unwrap();
        assert!(status.success(), "Drop CTRL RAM helper build failed");
        let bytes = fs::read(out).unwrap();
        let entry = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        assert_eq!(bytes[..4], 0x2001c610u32.to_le_bytes());
        assert!(
            bytes.len() <= 4096
                && entry & 1 == 1
                && (0x20018064..0x20018000 + bytes.len() as u32).contains(&entry)
        );
    }
}

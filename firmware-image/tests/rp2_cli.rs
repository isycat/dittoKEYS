#![cfg(feature = "rp2-cli")]
use std::{fs, path::PathBuf, process::Command};

const RP2040: &str = "---\nfamily: rp2040\nflash_bytes: 8192\napplication_start: 0x10000000\napplication_end: 0x10001000\n...\n";

struct TestDir(PathBuf);
impl TestDir {
    fn new() -> Self {
        let name = std::thread::current().name().unwrap().to_owned();
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("rp2-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("input.bin"), [0x73; 257]).unwrap();
        fs::write(dir.join("board.yaml"), RP2040).unwrap();
        Self(dir)
    }

    fn run(&self, args: &[&str], expected: &str) {
        let output = Command::new(env!("CARGO_BIN_EXE_firmware-image"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        let log = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            output.status.success(),
            expected.is_empty(),
            "{args:?}: {log}"
        );
        assert!(log.contains(expected), "expected {expected:?}, got {log}");
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

const CHECK: &[&str] = &["--uf2", "board.yaml", "input.bin", "0x10000000"];
const EXPORT: &[&str] = &["--uf2", "board.yaml", "input.bin", "0x10000000", "new.uf2"];
const VERIFY: &[&str] = &[
    "--verify-uf2",
    "board.yaml",
    "input.bin",
    "0x10000000",
    "new.uf2",
];

#[test]
fn all_families_roundtrip_and_reject_corruption() {
    let dir = TestDir::new();
    let path = dir.0.join("new.uf2");
    for (family, id, e10) in [
        ("rp2040", 0x56, ""),
        ("rp2350-arm-secure", 0x59, "false"),
        ("rp2350-riscv", 0x5a, "0x10001000"),
        ("rp2350-arm-nonsecure", 0x5b, "0x10001000"),
    ] {
        let mut yaml = RP2040.replace("rp2040", family);
        if !e10.is_empty() {
            yaml = yaml.replace("...", &format!("rp2350_e10: {e10}\n..."));
        }
        fs::write(dir.0.join("board.yaml"), yaml.replace('\n', "\r\n")).unwrap();
        dir.run(CHECK, "");
        assert!(!path.exists());
        dir.run(EXPORT, "");
        let mut bytes = fs::read(&path).unwrap();
        dir.run(VERIFY, "");
        dir.run(EXPORT, "firmware-image:");
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let offset = if e10.starts_with("0x") { 512 } else { 0 };
        assert_eq!(bytes.len(), offset + 1024);
        if offset != 0 {
            assert_eq!(bytes[28], 0x57);
            assert_eq!(bytes[12..16], 0x10001000u32.to_le_bytes());
            bytes[32] ^= 1;
            fs::write(&path, &bytes).unwrap();
            dir.run(VERIFY, "workaround block");
            bytes[32] ^= 1;
        }
        assert_eq!(bytes[offset + 28..offset + 32], [id, 0xff, 0x8b, 0xe4]);
        assert_eq!(bytes[offset + 544], 0x73);
        assert_eq!(bytes[offset + 545], 0);
        for (byte, error) in [
            (12, "wrong address"),
            (28, "wrong family"),
            (545, "wrong data"),
        ] {
            bytes[offset + byte] ^= 1;
            fs::write(&path, &bytes).unwrap();
            dir.run(VERIFY, error);
            bytes[offset + byte] ^= 1;
        }
        fs::remove_file(&path).unwrap();
    }
}

#[test]
fn nonzero_link_origin_preserves_the_reserved_prefix() {
    let dir = TestDir::new();
    let yaml = RP2040
        .replace("0x10001000", "0x10002000")
        .replace("0x10000000", "0x10001000");
    fs::write(dir.0.join("board.yaml"), yaml).unwrap();
    let mut args = EXPORT.to_vec();
    args[3] = "0x10001000";
    dir.run(&args, "");
    let bytes = fs::read(dir.0.join("new.uf2")).unwrap();
    assert_eq!(bytes[12..16], 0x10001000u32.to_le_bytes());
    assert_eq!(bytes[524..528], 0x10001100u32.to_le_bytes());
    args[0] = "--verify-uf2";
    dir.run(&args, "");
}

#[test]
fn shared_board_matches_the_standalone_image_and_checks_wiring() {
    let dir = TestDir::new();
    let path = dir.0.join("board.yaml");
    let image = dir.0.join("new.uf2");
    let matrix = include_str!("../../rp2/tests/compile/rp2040.yaml");
    let board = matrix.replace("...", "name: Test\nuf2:\n  family: rp2040\n  flash_bytes: 8192\n  application_start: 0x10000000\n  application_end: 0x10001000\n...");
    dir.run(EXPORT, "");
    let legacy = fs::read(&image).unwrap();
    fs::remove_file(&image).unwrap();
    for (invalid, error) in [
        (
            board.replace("chip: rp2040", "chip: rp2350\npackage: A"),
            "requires chip",
        ),
        (board.replace("GP29", "GP30"), "GPIO"),
        (
            board.replace("uf2:", "reserved_pins: [GP1]\nuf2:"),
            "reserved",
        ),
        (board.replace("uf2:", "flash_bytes: 4096\nuf2:"), "together"),
        (board.replace("uf2:", "uf2: {}\nuf2:"), "duplicate"),
        (
            board.replace("  flash_bytes:", "  flash_bytes: 4096\n  flash_bytes:"),
            "duplicate",
        ),
        (board.replace("Test", "&name Test"), "anchors"),
        (board.replace("Test", "!!str Test"), "tags"),
        (matrix.to_string(), "missing uf2"),
    ] {
        fs::write(&path, invalid).unwrap();
        dir.run(EXPORT, error);
        assert!(!image.exists());
    }
    fs::write(&path, board).unwrap();
    dir.run(EXPORT, "");
    dir.run(VERIFY, "");
    assert_eq!(fs::read(&image).unwrap(), legacy);
}

#[test]
fn descriptor_ambiguity_fails_before_output_creation() {
    let dir = TestDir::new();
    let rp2350 = RP2040.replace("rp2040", "rp2350-arm-secure");
    for (bad, expected) in [
        (RP2040.replace("...", ""), "end the YAML"),
        (format!("{RP2040}{RP2040}"), "exactly one"),
        (
            RP2040.replace("...", "\"family\": rp2040\n..."),
            "duplicate field",
        ),
        (
            RP2040.replace("...", "unknown: true\n..."),
            "unexpected field",
        ),
        (
            RP2040.replace("...", "rp2350_e10: false\n..."),
            "unexpected field",
        ),
        (RP2040.replace("rp2040", "rp2350"), "unsupported RP2"),
        (RP2040.replace("8192", "\"8192\""), "unsigned"),
        (RP2040.replace("8192", "true"), "unsigned"),
        (RP2040.replace("8192", "[8192]"), "scalar value"),
        (RP2040.replace("8192", "4294967296"), "unsigned"),
        (RP2040.replace("8192", "8193"), "whole sectors"),
        (RP2040.replace("0x10001000", "0x10003000"), "whole sectors"),
        (RP2040.replace("0x10001000", "0x10000000"), "whole sectors"),
        (RP2040.replace("0x10000000", "0x10000001"), "whole sectors"),
        (rp2350.clone(), "missing rp2350_e10"),
        (
            rp2350.replace("...", "rp2350_e10: true\n..."),
            "reserved sector",
        ),
        (
            rp2350.replace("...", "rp2350_e10: 0x10000000\n..."),
            "separate aligned",
        ),
        (
            rp2350.replace("...", "rp2350_e10: 0x10002000\n..."),
            "separate aligned",
        ),
    ] {
        fs::write(dir.0.join("board.yaml"), bad).unwrap();
        dir.run(EXPORT, expected);
        assert!(!dir.0.join("new.uf2").exists());
    }
}

#[test]
fn linked_binary_must_fit_and_match_the_declared_origin() {
    let dir = TestDir::new();
    let mut args = EXPORT.to_vec();
    args[3] = "0x10001000";
    dir.run(&args, "differs from application_start");
    args[3] = "0x10000000";
    args[4] = "board.yaml";
    dir.run(&args, "expected a .uf2");
    for (data, error) in [
        (&[][..], "empty file"),
        (&[0; 4097], "at most 4096"),
        (&[0; 256], "blank application"),
        (&[0xff; 256], "blank application"),
        (b"\x7fELF", "raw linked"),
        (b"UF2\nWQ]\x9e", "raw linked"),
    ] {
        fs::write(dir.0.join("input.bin"), data).unwrap();
        dir.run(EXPORT, error);
        assert!(!dir.0.join("new.uf2").exists());
    }
    fs::write(dir.0.join("input.bin"), [0x73; 4096]).unwrap();
    dir.run(EXPORT, "");
    dir.run(VERIFY, "");
}

//! Exercise the shipped application with the actual browser renderer.
use std::{fs, path::Path, process::Command};

#[test]
#[ignore = "requires target/web, Node.js 22+ and a local Chromium browser"]
fn browser_display() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    assert_eq!(
        fs::read(root.join("target/web/Inter-LICENSE.txt")).unwrap(),
        include_bytes!("../../configurator/fonts/Inter-LICENSE")
    );
    let status = Command::new("node")
        .current_dir(root)
        .arg("web-package/tests/display.mjs")
        .status()
        .expect("Run with Node.js 22 or later");
    assert!(status.success(), "Packaged web display test failed");
}

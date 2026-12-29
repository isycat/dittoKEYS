//! Exercise the shipped application with the actual browser renderer.
use std::{fs, path::Path, process::Command};

#[test]
#[ignore = "requires target/web, Node.js 22+ and a local Chromium browser"]
fn browser_display() {
    run(&[]);
}

#[test]
#[ignore = "requires target/web, Node.js 22+ and a local Chromium browser"]
fn browser_behaviour() {
    run(&["--behaviour"]);
}

#[test]
#[ignore = "local WASM benchmark, needs target/web, Node.js 22+ and Chromium WebGPU"]
fn browser_performance() {
    run(&["--benchmark"]);
}

fn run(args: &[&str]) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = if args.contains(&"--benchmark")
        && std::env::var("DITTOKEYS_BENCH_BASELINE").as_deref() == Ok("1")
    {
        "target/web-benchmark-baseline"
    } else {
        "target/web"
    };
    for font in ["Inter", "JetBrainsMono", "RobotoFlex", "SourceCodePro"] {
        let source = root.join("configurator/fonts").join(font);
        assert_eq!(
            fs::read(root.join(dir).join(format!("{font}-LICENSE.txt"))).unwrap(),
            fs::read(format!("{}-LICENSE", source.display())).unwrap()
        );
    }
    let status = Command::new("node")
        .current_dir(root)
        .arg("web-package/tests/display.mjs")
        .args(args)
        .status()
        .expect("Run with Node.js 22 or later");
    assert!(status.success(), "Packaged web display test failed");
}

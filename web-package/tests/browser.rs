//! Compile the production transport modules and run them in isolated Node
//! Web Streams. This test never loads the configurator or requests hardware.
use std::{path::Path, process::Command};

#[test]
#[ignore = "requires target/web, Node.js 20+ and the DITTOKEYS_BUNDLE used to build it"]
fn packaged_configurator() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let web = root.join("target/web");
    let html = std::fs::read_to_string(web.join("index.html")).unwrap();
    assert!(html.contains(r#"rel="icon" type="image/png" href="./dittoKEYS.png""#));
    let icon = std::fs::read(web.join("dittoKEYS.png")).unwrap();
    assert!(icon == include_bytes!("../../configurator/icons/dittoKEYS.png"));
    let bundle = std::env::var_os("DITTOKEYS_BUNDLE").expect("missing firmware bundle");
    // Load the actual generated bindings in memory. Only expose the import
    // factory to the test so it can instantiate without starting a browser UI.
    let status = Command::new("node")
        .current_dir(root.join("target/web"))
        .arg("--input-type=module")
        .arg("-e")
        .arg(r#"
            import {readFileSync} from "node:fs";
            import {join} from "node:path";
            import {gzipSync} from "node:zlib";
            const bytes = readFileSync("configurator_bg.wasm");
            const js = readFileSync("configurator.js", "utf8");
            const module = await WebAssembly.compile(bytes);
            const source = Buffer.from(js + "\nexport {__wbg_get_imports};");
            const bindings = await import("data:text/javascript;base64," + source.toString("base64"));
            const instance = await WebAssembly.instantiate(module, bindings.__wbg_get_imports());
            if (typeof instance.exports.__wbindgen_start !== "function" || !instance.exports.memory)
                throw Error("Missing WASM startup or memory");
            console.log(bytes.length, "WASM bytes,", gzipSync(bytes).length, "gzipped");
            for (const asset of ["both/isycat.bin", "native/isycat.bin", "via/isycat.bin", "both/via.json"]) {
                const data = readFileSync(join(process.env.DITTOKEYS_BUNDLE, asset));
                const offset = bytes.indexOf(data);
                if (!data.length || offset < 0) throw Error("Missing or stale " + asset);
                if (bytes.indexOf(data, offset + 1) >= 0) throw Error("Duplicate " + asset);
            }
        "#)
        .env("DITTOKEYS_BUNDLE", std::fs::canonicalize(bundle).unwrap())
        .status()
        .expect("Install Node.js 20+ to check the packaged web build");
    assert!(status.success(), "Packaged configurator failed validation");
}

fn fixture(root: &Path, dir: &Path, name: &str, features: &str) {
    let status = Command::new(env!("CARGO"))
        .current_dir(root)
        .env("DITTOKEYS_WEB_IMAGE", "test-id")
        .args([
            "rustc",
            "--locked",
            "--offline",
            "--target",
            "wasm32-unknown-unknown",
            "--manifest-path",
            "tests/browser/Cargo.toml",
            "--features",
            features,
            "--target-dir",
        ])
        .arg(dir)
        // The unoptimized fixture holds the editor, two full snapshots
        // and the firmware peer in the same WASM module.
        .args(["--", "-C", "link-arg=-zstack-size=8388608"])
        .status()
        .unwrap();
    assert!(status.success(), "Failed to compile WASM test fixture");
    wasm_bindgen_cli_support::Bindgen::new()
        .input_path(dir.join("wasm32-unknown-unknown/debug/browser_test.wasm"))
        .out_name(name)
        .nodejs(true)
        .unwrap()
        .typescript(false)
        .generate(dir)
        .unwrap();
}

#[test]
fn offline_browser_transports() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = root.join("target/browser");
    fixture(root, &dir, "via_peer", "via");
    fixture(root, &dir, "browser_test", "native,loader-test");
    let status = Command::new("node")
        .current_dir(root)
        .args(["--unhandled-rejections=strict", "tests/browser/fakes.cjs"])
        .arg(dir.join("browser_test.js"))
        .arg(dir.join("via_peer.js"))
        .status()
        .expect("Install Node.js 20+ to run the browser transport tests");
    assert!(status.success(), "Browser transport checks failed");
    let status = Command::new("node")
        .current_dir(root)
        .args(["--unhandled-rejections=strict", "tests/browser/build.cjs"])
        .arg(dir.join("browser_test.js"))
        .status()
        .expect("Install Node.js 20+ to run the browser build tests");
    assert!(status.success(), "Browser build checks failed");
}

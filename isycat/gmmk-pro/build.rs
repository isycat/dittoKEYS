use std::{env, fs, path::PathBuf};
use yaml_rust::{Yaml, YamlEmitter, YamlLoader, yaml::Hash};

fn load(src: &str) -> Yaml {
    assert_eq!(src.trim_end().lines().last(), Some("..."));
    let mut docs = YamlLoader::load_from_str(src).unwrap();
    assert_eq!(docs.len(), 1);
    docs.pop().unwrap()
}

fn dump(doc: &Yaml) -> String {
    let mut out = String::new();
    YamlEmitter::new(&mut out).dump(doc).unwrap();
    out + "\n...\n"
}

fn table<'a>(mut doc: &'a mut Yaml, path: &[&str]) -> &'a mut Hash {
    for name in path {
        let Yaml::Hash(items) = doc else {
            panic!("expected mapping at {path:?}")
        };
        doc = items.get_mut(&Yaml::String(name.to_string())).unwrap();
    }
    let Yaml::Hash(items) = doc else {
        panic!("expected mapping at {path:?}")
    };
    items
}

fn main() {
    if env::var_os("CARGO_FEATURE_FIRMWARE").is_some()
        && env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none")
    {
        let memory: &[u8] = match env::var("TARGET").unwrap().as_str() {
            "thumbv7em-none-eabihf" => include_bytes!("../../gmmk-pro-rev1/memory.x"),
            "thumbv7m-none-eabi" => include_bytes!("../../gmmk-pro-rev2/memory.x"),
            _ => panic!("Select the GMMK Pro rev1 or rev2 MCU target"),
        };
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
        fs::write(out.join("memory.x"), memory).unwrap();
        println!("cargo:rustc-link-search={}", out.display());
        println!("cargo:rustc-link-arg-examples=-Tlink.x");
    }
    // All four devices share a single VIA matrix. The physical board supplies
    // both the actual exposed keys and the LED wiring at run time.
    let mut board = load(include_str!("../../gmmk-pro-rev1/board.yaml"));
    let cols = board["matrix"]["read"].as_vec().unwrap().len();
    for source in [
        include_str!("../../gmmk-pro-rev1/iso/board.yaml"),
        include_str!("../../gmmk-pro-rev2/board.yaml"),
        include_str!("../../gmmk-pro-rev2/iso/board.yaml"),
    ] {
        let variant = load(source);
        for field in ["vid", "pid"] {
            assert_eq!(board["usb"][field], variant["usb"][field]);
        }
        for field in ["read", "strobe"] {
            assert_eq!(
                board["matrix"][field].as_vec().unwrap().len(),
                variant["matrix"][field].as_vec().unwrap().len()
            );
        }
        assert_eq!(board["matrix"]["debounce"], variant["matrix"]["debounce"]);
        assert_eq!(board["encoder"]["press"], variant["encoder"]["press"]);
    }
    table(&mut board, &[]).remove(&Yaml::String("leds".into()));
    let mut layout = load(gmmk_pro::ANSI_LAYOUT);
    let mut map = load(include_str!("keymap.yaml"));
    let keys = table(&mut layout, &["keys"]);
    for (name, key) in load(gmmk_pro::ISO_LAYOUT)["keys"].as_hash().unwrap() {
        let found = keys.entry(name.clone()).or_insert_with(|| key.clone());
        assert_eq!(found["m"], key["m"], "matrix conflict for {name:?}");
    }
    let base = table(&mut map, &["layers", "base", "keys"]);
    for source in [gmmk_pro::ANSI_KEYMAP, gmmk_pro::ISO_KEYMAP] {
        for (key, action) in load(source)["layers"]["base"]["keys"].as_hash().unwrap() {
            base.entry(key.clone()).or_insert_with(|| action.clone());
        }
    }

    // Only the four navigation groups present in the GMMK VIA definition.
    let mut features = load(include_str!("../features.yaml"));
    table(&mut features, &["remaps", "groups"])
        .remove(&Yaml::String("home_end".into()))
        .unwrap();
    let board = dump(&board);
    let mut settings = keyboard_config::engine_settings(&board, &dump(&features), &dump(&map));
    let paint = &features["lighting"]["paint"];
    let palette = paint["palette"]["defaults"]
        .as_vec()
        .unwrap()
        .iter()
        .map(|hsv| {
            let [h, s, v]: &[Yaml; 3] = hsv.as_vec().unwrap().as_slice().try_into().unwrap();
            [h, s, v].map(|n| u8::try_from(n.as_i64().unwrap()).unwrap())
        })
        .collect::<Vec<_>>();
    let timeout = paint["on_keyboard"]["timeout"]
        .as_str()
        .unwrap()
        .strip_suffix('s')
        .unwrap()
        .parse::<u32>()
        .unwrap()
        * 1000;
    settings +=
        &format!("pub const PALETTE:[[u8;3];15]={palette:?}; pub const TIMEOUT:u32={timeout};");
    let group_ids = features["remaps"]["groups"]
        .as_hash()
        .unwrap()
        .keys()
        .map(|group| match group.as_str().unwrap() {
            "ctrl_pgup_pgdn" => 5,
            "ctrl_arrows" => 8,
            "alt_arrows" => 9,
            "tab_arrows" => 10,
            _ => panic!("Missing GMMK VIA group id for {group:?}"),
        })
        .collect::<Vec<_>>();
    settings += &format!("pub const GROUPS:[u8;4]={group_ids:?};");
    keyboard_config::generate(&board, &dump(&layout), &dump(&map));

    // The four original images omit two bindings present in the dash build.
    settings += "pub const ORIGINAL:Map={let mut map=DEFAULT;";
    for (name, omissions) in map["original"].as_hash().unwrap() {
        let layer = map["layers"]
            .as_hash()
            .unwrap()
            .keys()
            .position(|k| k == name)
            .unwrap();
        for key in omissions.as_vec().unwrap() {
            let id = key.as_str().unwrap();
            let matrix = &layout["keys"][id]["m"];
            let index =
                matrix[0].as_i64().unwrap() as usize * cols + matrix[1].as_i64().unwrap() as usize;
            settings += &format!("map.keys[{layer}][{index}]=keyboard_core::Binding::TRANSPARENT;");
        }
    }
    settings += "map};";
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("settings.rs"),
        settings,
    )
    .unwrap();
}

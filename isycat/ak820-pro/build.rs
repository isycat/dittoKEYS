use yaml_rust::{Yaml, YamlEmitter, YamlLoader};

fn load(src: &str) -> Yaml {
    assert_eq!(src.trim_end().lines().last(), Some("..."));
    let mut docs = YamlLoader::load_from_str(src).unwrap();
    assert_eq!(docs.len(), 1);
    docs.pop().unwrap()
}

fn merge(base: &mut Yaml, overrides: Yaml) {
    match (base, overrides) {
        (Yaml::Hash(map), Yaml::Hash(changes)) => {
            for (key, value) in changes {
                if let Some(entry) = map.get_mut(&key) {
                    merge(entry, value);
                } else {
                    map.insert(key, value);
                }
            }
        }
        (entry, value) => *entry = value,
    }
}

fn main() {
    if std::env::var("TARGET").as_deref() == Ok("thumbv6m-none-eabi") {
        let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        println!("cargo:rustc-link-arg-examples=-T{root}/examples/linked/check.ld");
    }
    let mut map = load(include_str!("../../ak820-pro/keymap.yaml"));
    merge(&mut map, load(include_str!("keymap.yaml")));
    let mut text = String::new();
    YamlEmitter::new(&mut text).dump(&map).unwrap();
    text.push_str("\n...\n");
    keyboard_config::generate(
        include_str!("../../ak820-pro/board.yaml"),
        include_str!("../../ak820-pro/hardware_layout.yaml"),
        &text,
    );
}

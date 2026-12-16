fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        let out = std::env::var("OUT_DIR").unwrap();
        std::fs::write(format!("{out}/memory.x"), include_str!("memory.x")).unwrap();
        println!("cargo:rustc-link-search={out}");
        println!("cargo:rustc-link-arg-bin=isycat=-Tlink.x");
        println!("cargo:rustc-link-arg-bin=isycat=-zmax-page-size=512");
    }
    keyboard_config::settings(
        drop_ctrl_v1::BOARD,
        drop_ctrl_v1::LAYOUT,
        drop_ctrl_v1::FEATURES,
        include_str!("features.yaml"),
        include_str!("keymap.yaml"),
    );
    keyboard_config::generate(
        drop_ctrl_v1::BOARD,
        drop_ctrl_v1::LAYOUT,
        include_str!("keymap.yaml"),
    );
    #[cfg(feature = "via")]
    menus();
}

#[cfg(feature = "via")]
fn menus() {
    use keyboard_config::via::{Value, json};
    keyboard_config::via::menus(include_str!("features.yaml"), |features| {
        // v12 wire IDs remain stable when the YAML group order changes.
        let mut group_ids = Vec::new();
        let mut navigation = Vec::new();
        let item = |id: u8, kind: &str, label: &str| json!({"label":label,"type":kind,"content":[format!("id_isycat_{id}"),0,id]});
        let options = |mut field: Value, choices: Value| {
            field["options"] = choices;
            field
        };
        let show = |mut field: Value, condition: &str| {
            field["showIf"] = json!(condition);
            field
        };
        let range = |id, label, low| options(item(id, "range", label), json!([low, 255]));
        let toggle = |id, label| item(id, "toggle", label);
        let groups = features["remaps"]["groups"].as_hash().unwrap();
        let mut names: Vec<_> = groups.keys().map(|n| n.as_str().unwrap()).collect();
        names.sort_unstable();
        for (name, group) in groups {
            let id = match name.as_str().unwrap() {
                "ctrl_pgup_pgdn" => 5,
                "home_end" => 68,
                "ctrl_arrows" => 8,
                "alt_arrows" => 9,
                "tab_arrows" => 10,
                other => 128 + names.binary_search(&other).unwrap() as u8,
            };
            group_ids.push(id);
            navigation.push(toggle(id, group["setting"]["label"].as_str().unwrap()));
        }
        let effects = [
            ("Solid Color", 1),
            ("Breathing", 5),
            ("Cycle All", 12),
            ("Cycle Left Right", 13),
            ("Cycle Up Down", 14),
            ("Rainbow Moving Chevron", 15),
            ("Cycle Spiral", 19),
            ("Raindrops", 23),
            ("Solid Reactive", 34),
            ("Splash", 41),
        ];
        let effect_ids = effects.map(|(_, id)| id);
        let effect_options = std::iter::once(("All Off", 0))
            .chain(effects)
            .collect::<Vec<_>>();
        let out = std::env::var("OUT_DIR").unwrap();
        std::fs::write(
            format!("{out}/via_ids.rs"),
            format!("const GROUPS:&[u8]=&{group_ids:?}; const EFFECTS:&[u8]=&{effect_ids:?};"),
        )
        .unwrap();
        let mut colours = Vec::new();
        let mut brushes = vec![String::from("Clear (show effect)")];
        let palette = &features["lighting"]["paint"]["palette"];
        assert_eq!(palette["size"].as_i64(), Some(15));
        for n in 1..=15 {
            let label = format!("Colour {n}");
            colours.push(item(20 + n, "color", &label));
            colours.push(options(
                item(35 + n, "range", &format!("{label} brightness")),
                json!([0, 255]),
            ));
            brushes.push(label);
        }
        let tap_hold = &features["tap_hold"];
        let mut keys = Vec::new();
        for n in 1..=4 {
            for (field, base) in [("tap", 50), ("hold", 54)] {
                let label = tap_hold["slot"][field]["setting"]["label"]
                    .as_str()
                    .unwrap()
                    .replace("{n}", &n.to_string());
                keys.push(item(base + n, "keycode", &label));
            }
        }
        keys.push(range(59, "Hold after (×10 ms)", 5));
        let game = &features["custom"]["settings"]["game"];
        let mut game_items = Vec::new();
        for (name, id) in [
            ("active", 60),
            ("follow_num_lock", 65),
            ("f1_swap", 61),
            ("f1_target", 62),
            ("bypass", 63),
            ("led", 64),
            ("led_colour", 66),
            ("led_brightness", 67),
        ] {
            let setting = &game["items"][name];
            let label = setting["label"].as_str().unwrap_or(if id == 66 {
                "F1 light colour"
            } else {
                "F1 light brightness"
            });
            game_items.push(match id {
                62 => show(item(id, "keycode", label), "{id_isycat_61} == 1"),
                66 => show(item(id, "color", label), "{id_isycat_64} == 1"),
                67 => show(range(id, label, 0), "{id_isycat_64} == 1"),
                _ => toggle(id, label),
            });
        }
        let button = |name: &str, label: &str, value| json!({"label":label,"type":"button","options":[value],"content":[name,0,20]});
        json!([
            {"label":"Lighting","content":[
                {"label":"Backlight","content":[
                    options(item(1,"dropdown","Zones"),json!(["All","Keys only","Underglow only","Off"])),
                    {"label":"Brightness","type":"range","options":[0,255],"content":["id_qmk_rgb_matrix_brightness",3,1]},
                    {"label":"Effect","type":"dropdown","options":effect_options,"content":["id_qmk_rgb_matrix_effect",3,2]},
                    {"label":"Effect Speed","type":"range","options":[0,255],"content":["id_qmk_rgb_matrix_effect_speed",3,3]},
                    {"label":"Colour","type":"color","content":["id_qmk_rgb_matrix_color",3,4]}
                ]},
                {"label":"Underglow","content":[
                    options(item(13,"dropdown","Underglow"),json!(["Same as keys","Own colour","Own colour, breathing","Rainbow","Off"])),
                    show(item(14,"color","Colour"),"{id_isycat_13} == 1 || {id_isycat_13} == 2"),
                    show(range(15,"Brightness",0),"{id_isycat_13} != 0 && {id_isycat_13} != 4")
                ]},
                {"label":"Per-key colours","content":[
                    toggle(19,"Show painted key colours"),options(item(17,"dropdown","Brush"),json!(brushes)),
                    toggle(16,"Paint mode (press keys to paint, typing disabled)"),
                    button("id_isycat_paint_clear","Clear all painted keys",1),
                    button("id_isycat_paint_fill","Fill all keys with the brush",2)
                ]},
                {"label":"Colour palette","content":colours},
                {"label":"Scroll Lock indicator","content":[
                    toggle(2,"Show Scroll Lock on its key"),
                    show(item(3,"color","Colour"),"{id_isycat_2} == 1"),
                    show(range(4,"Brightness",0),"{id_isycat_2} == 1")
                ]}
            ]},
            {"label":"Tweaks","content":[
                {"label":"Typing","content":[
                    options(item(69,"dropdown","Host input method"),json!(["Windows","Linux","macOS"])),
                    toggle(70,"Tap AltGr alone for Right Alt")
                ]},
                {"label":"Device","content":[
                    options(item(71,"range","LED refresh (fps)"),json!([10,100])),
                    toggle(72,"Always power the extra USB port"),
                    toggle(73,"Reduce LED current on weak USB power"),
                    toggle(74,"N-key rollover")
                ]},
                {"label":"AltGr","content":[toggle(6,"Enable AltGr layer"),toggle(11,"Also on a plain Right Alt key"),toggle(12,"Use extra letter keys")]},
                {"label":"Navigation","content":navigation},
                {"label":"Tap/Hold keys","content":keys},
                {"label":game["label"].as_str().unwrap(),"content":game_items},
                {"label":"Play / Next key","content":[range(7,"Double-tap window (×10 ms)",10)]}
            ]}
        ])
    });
}

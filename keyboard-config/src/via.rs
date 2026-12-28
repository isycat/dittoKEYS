use super::*;
pub use serde_json::{Value, json};

/// Extend the generated VIA v3 definition with the firmware's controls.
/// Only the host build parses YAML or links the JSON serializer.
pub fn menus(features: &str, build: impl FnOnce(&Yaml) -> Value) {
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("via.json");
    let mut definition: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    definition["menus"] = build(&parse(features));
    fs::write(path, serde_json::to_vec_pretty(&definition).unwrap()).unwrap();
}

pub(super) fn export(
    board: &Yaml,
    positions: &[(f32, f32, usize)],
    shapes: &[(f32, f32, Option<[f32; 4]>)],
    texts: &[(&str, &str)],
    actions: &[&str],
    (rows, cols): (usize, usize),
    encoder: Option<usize>,
) {
    let mut layout = Vec::new();
    let mut next_y = 0.;
    for row in positions.chunk_by(|a, b| a.0 == b.0) {
        let mut next_x = 0.;
        let mut items = Vec::new();
        for &(y, x, id) in row {
            let mut options = json!({});
            if items.is_empty() && y != next_y {
                options["y"] = json!(y - next_y)
            }
            if x != next_x {
                options["x"] = json!(x - next_x)
            }
            let (w, h, secondary) = shapes[id];
            if w != 1. {
                options["w"] = json!(w)
            }
            if h != 1. {
                options["h"] = json!(h)
            }
            if let Some([dx, dy, w2, h2]) = secondary {
                options["x2"] = json!(dx);
                options["y2"] = json!(dy);
                options["w2"] = json!(w2);
                options["h2"] = json!(h2);
            }
            if options != json!({}) {
                items.push(options)
            }
            let mut label = format!("{},{}", id / cols, id % cols);
            if encoder == Some(id) {
                label.push_str("\n\n\n\n\n\n\n\n\ne0");
            }
            items.push(json!(label));
            next_x = x + w;
        }
        next_y = row[0].0 + 1.;
        layout.push(items);
    }
    // Retain legacy indices so saved bindings never shift as features are added.
    let mut custom = Vec::new();
    for slot in 0..if texts.is_empty() { actions.len() } else { 16 } {
        let action = actions.get(slot).copied().unwrap_or("");
        let label = if action.is_empty() {
            format!("Reserved {slot}")
        } else {
            action.to_string()
        };
        custom.push(json!({"name":label,"title":label,"shortName":label}));
    }
    for &(plain, shift) in texts {
        let name = format!("Type {plain}");
        custom.push(
            json!({"name":name,"title":format!("{name} (Shift → {shift})"),"shortName":plain}),
        );
    }
    let usb = |key: &str| format!("0x{:04X}", index(&board["usb"][key]));
    let definition = json!({
      "name":string(&board["name"]),"vendorId":usb("vid"),"productId":usb("pid"),
      "matrix":{"rows":rows,"cols":cols},"keycodes":["qmk_lighting"],"customKeycodes":custom,
      "layouts":{"keymap":layout}
    });
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("via.json"),
        serde_json::to_vec_pretty(&definition).unwrap(),
    )
    .unwrap();
}

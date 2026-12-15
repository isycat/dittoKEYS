use compost_components::{
    ComponentsPackage,
    alignment::Alignment,
    column::column,
    md3::{
        surface::{SurfaceStyle, surface},
        text::text,
        theme::{MaterialColorScheme, MaterialTheme, material_theme},
    },
    row::row,
    shape_def::{RoundedCorner, Shape},
    spacer::spacer,
};
use compost_foundation::modifier::ModifierExt as _;
use compost_ui::{Color, Dp, EntryPoint, Modifier, compost, remember};
use isycat::{DEFAULT, KEYS, Map};

fn color(rgb: u32) -> Color {
    Color::from_srgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255)
}
fn rounded(radius: f64) -> Shape {
    let c = RoundedCorner::relative(0., Dp(radius), 2.);
    Shape::RoundedRectangle {
        top_left: c,
        top_right: c,
        bottom_left: c,
        bottom_right: c,
    }
}
#[derive(Clone, PartialEq)]
struct Editor {
    map: Map,
    layer: usize,
    key: usize,
    copy: bool,
    undo: Vec<Map>,
    redo: Vec<Map>,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            map: DEFAULT,
            layer: 0,
            key: 25,
            copy: false,
            undo: vec![],
            redo: vec![],
        }
    }
}
impl Editor {
    fn edit(&mut self, change: impl FnOnce(&mut Map)) {
        let before = self.map.clone();
        change(&mut self.map);
        if before != self.map {
            if self.undo.len() == 64 {
                self.undo.remove(0);
            }
            self.undo.push(before);
            self.redo.clear();
        }
        self.copy = false;
    }
    fn select(&mut self, index: usize) {
        if self.copy {
            let (l, k) = (self.layer, self.key);
            let b = self.map.resolve(l, index).unwrap().binding;
            self.edit(|m| m.keys[l][k] = b);
        } else {
            self.key = index
        }
    }
    fn history(&mut self, undo: bool) {
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        if let Some(old) = from.pop() {
            to.push(std::mem::replace(&mut self.map, old))
        }
        self.copy = false;
    }
}

fn label(name: &str) -> String {
    match name {
        "Layer(altgr)" => "AltGr",
        "Layer(fn)" => "Fn",
        "TapHold(1)" => "TH1",
        "TapDance(pause)" => "Play",
        "PrintScreen" => "Prt",
        "ScrollLock" => "Scr",
        "Backspace" => "Back",
        "Custom(usb_extra_port)" => "USB",
        "Custom(game_toggle)" => "Game",
        "Hold(500ms, Bootloader)" => "Hold",
        "Lighting.NextZone" => "Zone",
        "Semicolon" => ";",
        "Grave" => "`",
        "Quote" => "'",
        "Minus" => "-",
        "Equal" => "=",
        "LBracket" => "[",
        "RBracket" => "]",
        "Backslash" => "\\",
        "Slash" => "/",
        "Comma" => ",",
        "Dot" => ".",
        "None" => "–",
        "Left" => "←",
        "Right" => "→",
        "Down" => "↓",
        "Up" => "↑",
        "Consumer.VolumeDown" => "Vol−",
        "Consumer.VolumeUp" => "Vol+",
        "Consumer.Mute" => "Mute",
        "Consumer.PlayPause" => "Play",
        "Consumer.Stop" => "Stop",
        _ => name.trim_start_matches("Rgb."),
    }
    .chars()
    .take(5)
    .collect()
}
#[compost]
fn app() {
    let state = remember(Editor::default);
    material_theme()
        .theme(|| MaterialTheme::from_color_scheme(MaterialColorScheme::dark()))
        .child(move || {
            surface()
                .style(SurfaceStyle::Filled {
                    color: color(0x111118),
                })
                .modifier(Modifier::new().fill_max_size())
                .content_alignment(Alignment::Center)
                .child(move || {
                    let e = state.get();
                    let (no_undo, no_redo) = (e.undo.is_empty(), e.redo.is_empty());
                    let (l, k) = (e.layer, e.key);
                    let selected = e.map.resolve(l, k).unwrap();
                    let layers = e.map.layers;
                    let tile =
                        move |title: String,
                              width: f64,
                              active: bool,
                              dim: bool,
                              click: Box<dyn Fn() + Send + Sync>| {
                            surface()
                                .modifier(Modifier::new().width(Dp(width)).height(Dp(36.)))
                                .shape(rounded(9.))
                                .style(SurfaceStyle::Filled {
                                    color: color(if active {
                                        0xbcb1f1
                                    } else if dim {
                                        0x1d1c28
                                    } else {
                                        0x2b2a3a
                                    }),
                                })
                                .content_alignment(Alignment::Center)
                                .accessibility_label(title.clone())
                                .on_click(move || click())
                                .child(move || {
                                    text(title.clone())
                                        .single_line(true)
                                        .size(Dp(if width < 50. { 12. } else { 14. }))
                                        .color(color(if active {
                                            0x1f1650
                                        } else if dim {
                                            0xa9a7c1
                                        } else {
                                            0xecebf5
                                        }));
                                });
                        };
                    column().item_spacing(Dp(14.)).children(move || {
                        row().item_spacing(Dp(12.)).children(move || {
                            text(isycat::NAME).size(Dp(28.)).color(color(0xecebf5));
                            text("isycat  /  Offline preview").color(color(0x9fd0e0));
                            tile(
                                "Undo".into(),
                                76.,
                                false,
                                no_undo,
                                Box::new(move || state.with_mut(|s| s.history(true))),
                            );
                            tile(
                                "Redo".into(),
                                76.,
                                false,
                                no_redo,
                                Box::new(move || state.with_mut(|s| s.history(false))),
                            );
                        });
                        row().item_spacing(Dp(6.)).children(move || {
                            for (i, layer) in layers.iter().enumerate() {
                                tile(
                                    layer.name.into(),
                                    84.,
                                    l == i,
                                    false,
                                    Box::new(move || {
                                        state.with_mut(|s| {
                                            s.layer = i;
                                            s.copy = false
                                        })
                                    }),
                                );
                            }
                            if l != 0 {
                                tile(
                                    format!("Parent · {}", layers[layers[l].parent].name),
                                    142.,
                                    false,
                                    false,
                                    Box::new(move || {
                                        state.with_mut(|s| {
                                            s.edit(|m| {
                                                for n in 1..=layers.len() {
                                                    if m.set_parent(
                                                        l,
                                                        (layers[l].parent + n) % layers.len(),
                                                    ) {
                                                        break;
                                                    }
                                                }
                                            })
                                        })
                                    }),
                                );
                            }
                        });
                        column().item_spacing(Dp(4.)).children(move || {
                            for keys in KEYS.chunk_by(|a, b| a.y == b.y) {
                                let first = keys[0];
                                if first.y == 1.5 {
                                    spacer().modifier(Modifier::new().height(Dp(8.)));
                                }
                                row().children(move || {
                                    let mut x = 0.;
                                    let map = state.get().map;
                                    for key in keys {
                                        let gap = (key.x - x).max(0.) as f64 * 40.;
                                        if gap > 0.5 {
                                            spacer().modifier(Modifier::new().width(Dp(gap)));
                                        }
                                        let i = key.index;
                                        let b = map.resolve(l, i).unwrap();
                                        tile(
                                            label(b.binding.name),
                                            key.width as f64 * 40. - 4.,
                                            i == k,
                                            b.source != l,
                                            Box::new(move || state.with_mut(|s| s.select(i))),
                                        );
                                        spacer().modifier(Modifier::new().width(Dp(4.)));
                                        x = key.x + key.width;
                                    }
                                });
                            }
                        });
                        let id = KEYS.iter().find(|key| key.index == k).unwrap().id;
                        let mods = match selected.mods {
                            64 => "RAlt + ",
                            1 => "Ctrl + ",
                            _ => "",
                        };
                        let shift = selected
                            .binding
                            .shift
                            .map(|v| format!("   Shift → {v}"))
                            .unwrap_or_default();
                        text(format!(
                            "{}    →    {mods}{}{shift}     ·     from {}",
                            id.to_uppercase(),
                            selected.binding.name,
                            layers[selected.source].name
                        ))
                        .size(Dp(18.))
                        .color(color(0xbcb1f1));
                        row().item_spacing(Dp(8.)).children(move || {
                            tile(
                                if e.copy {
                                    "Cancel copy"
                                } else {
                                    "Copy from key"
                                }
                                .into(),
                                128.,
                                e.copy,
                                false,
                                Box::new(move || state.with_mut(|s| s.copy = !s.copy)),
                            );
                            tile(
                                "Restore default".into(),
                                140.,
                                false,
                                false,
                                Box::new(move || {
                                    state
                                        .with_mut(|s| s.edit(|m| m.keys[l][k] = DEFAULT.keys[l][k]))
                                }),
                            );
                            if l != 0 {
                                tile(
                                    "Transparent".into(),
                                    120.,
                                    false,
                                    false,
                                    Box::new(move || {
                                        state.with_mut(|s| {
                                            s.edit(|m| m.keys[l][k] = isycat::Binding::TRANSPARENT)
                                        })
                                    }),
                                );
                            }
                            tile(
                                "Disable".into(),
                                90.,
                                false,
                                false,
                                Box::new(move || {
                                    state.with_mut(|s| {
                                        s.edit(|m| m.keys[l][k] = isycat::Binding::NONE)
                                    })
                                }),
                            );
                        });
                        text(if e.copy {
                            "Select the key whose action you want to copy."
                        } else {
                            "Changes stay in this session. Dim keys inherit their action."
                        })
                        .color(color(0xa9a7c1));
                    });
                });
        });
}
fn entry() -> EntryPoint {
    EntryPoint::new(app).package(ComponentsPackage)
}
#[cfg(not(target_family = "wasm"))]
fn main() {
    entry().run_desktop().expect("open configurator");
}
#[cfg(target_family = "wasm")]
fn main() {}
#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() -> Result<(), wasm_bindgen::JsValue> {
    entry()
        .run_web()
        .map_err(|e| wasm_bindgen::JsValue::from_str(&e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copy_undo_redo() {
        let mut e = Editor::default();
        e.copy = true;
        e.select(26);
        assert_eq!(e.map.keys[0][25].name, "S");
        e.history(true);
        assert_eq!(e.map, DEFAULT);
        e.history(false);
        assert_eq!(e.map.keys[0][25].name, "S");
    }
}

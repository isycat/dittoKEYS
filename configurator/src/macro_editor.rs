//! Edit the same byte sequences the firmware executes and VIA exchanges.
use super::*;
use keyboard_core::macros::{CAPACITY, COUNT, Macros, Step, decode};
use yaml_rust::{Yaml, yaml::Hash};

pub const SHARED: usize = 488;

#[derive(Clone)]
pub struct Selection {
    pub slot: usize,
    pub key: u16,
    index: Option<usize>,
    delay: String,
    text: String,
    mode: Mode,
    epoch: u32,
}
impl Default for Selection {
    fn default() -> Self {
        Self {
            slot: 0,
            key: 4,
            index: None,
            delay: "100".into(),
            text: String::new(),
            mode: Mode::Append,
            epoch: 0,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Append,
    Before,
    Replace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    Tap(u8),
    Down(u8),
    Up(u8),
    Wait(u16),
    Text(String),
}
impl Item {
    fn push(&self, out: &mut Vec<u8>) {
        match self {
            Self::Tap(k) => out.extend([1, 1, *k]),
            Self::Down(k) => out.extend([1, 2, *k]),
            Self::Up(k) => out.extend([1, 3, *k]),
            Self::Wait(ms) => {
                out.extend([1, 4]);
                out.extend(ms.to_string().bytes());
                out.push(b'|')
            }
            Self::Text(s) => out.extend_from_slice(s.as_bytes()),
        }
    }
    fn label(&self, c: &Config) -> String {
        match self {
            Self::Tap(k) => format!("Tap {}", keymap::name(c, (*k).into())),
            Self::Down(k) => format!("Press {}", keymap::name(c, (*k).into())),
            Self::Up(k) => format!("Release {}", keymap::name(c, (*k).into())),
            Self::Wait(ms) => format!("{ms} ms"),
            Self::Text(text) => format!("“{}”", text.escape_debug().take(24).collect::<String>()),
        }
    }
    fn icon(&self) -> compost_ui::Asset {
        match self {
            Self::Tap(_) => outlined::KEYBOARD_SVG,
            Self::Down(_) => outlined::ARROW_DOWNWARD_SVG,
            Self::Up(_) => outlined::ARROW_UPWARD_SVG,
            Self::Wait(_) => outlined::TIMER_SVG,
            Self::Text(_) => outlined::TITLE_SVG,
        }
    }
    fn yaml(&self) -> Yaml {
        let (key, value) = match self {
            Self::Tap(k) => ("tap", Yaml::Integer((*k).into())),
            Self::Down(k) => ("press", Yaml::Integer((*k).into())),
            Self::Up(k) => ("release", Yaml::Integer((*k).into())),
            Self::Wait(ms) => ("delay_ms", Yaml::Integer((*ms).into())),
            Self::Text(text) => ("text", Yaml::String(text.clone())),
        };
        let mut map = Hash::new();
        map.insert(Yaml::String(key.into()), value);
        Yaml::Hash(map)
    }
    fn read(value: &Yaml) -> Option<Self> {
        let (key, item) = value.as_hash()?.iter().next()?;
        let keycode = || u8::try_from(item.as_i64()?).ok();
        Some(match key.as_str()? {
            "tap" => Self::Tap(keycode()?),
            "press" => Self::Down(keycode()?),
            "release" => Self::Up(keycode()?),
            "delay_ms" => Self::Wait(item.as_i64()?.try_into().ok()?),
            "text" => Self::text(item.as_str()?)?,
            _ => return None,
        })
    }
    fn text(s: &str) -> Option<Self> {
        (!s.is_empty() && s.len() <= CAPACITY && s.is_ascii() && !s.contains(['\0', '\u{1}']))
            .then(|| Self::Text(s.into()))
    }
}
fn sequence(macros: &Macros, slot: usize) -> Vec<Item> {
    let mut bytes = macros.get(slot).unwrap_or_default();
    let mut items = Vec::new();
    while let Some((step, rest)) = decode(bytes) {
        bytes = rest;
        let item = match step {
            Step::Tap(k) => Item::Tap(k),
            Step::Down(k) => Item::Down(k),
            Step::Up(k) => Item::Up(k),
            Step::Wait(ms) => Item::Wait(ms),
            Step::Ascii(k) => {
                if let Some(Item::Text(text)) = items.last_mut() {
                    text.push(k as char);
                    continue;
                }
                Item::Text((k as char).to_string())
            }
        };
        items.push(item)
    }
    items
}
fn replace(macros: &mut Macros, slot: usize, items: &[Item]) -> bool {
    let mut bytes = Vec::new();
    for item in items {
        item.push(&mut bytes);
        if bytes.len() > CAPACITY {
            return false;
        }
    }
    macros.replace(slot, &bytes)
}
pub fn yaml(macros: &Macros) -> Yaml {
    Yaml::Array(
        (0..COUNT)
            .map(|i| Yaml::Array(sequence(macros, i).iter().map(Item::yaml).collect()))
            .collect(),
    )
}
pub fn from_yaml(src: &Yaml) -> Option<Macros> {
    let mut m = Macros::default();
    let slots = src.as_vec()?;
    if slots.len() != COUNT {
        return None;
    }
    for (i, s) in slots.iter().enumerate() {
        let items = s
            .as_vec()?
            .iter()
            .map(Item::read)
            .collect::<Option<Vec<_>>>()?;
        if !replace(&mut m, i, &items) {
            return None;
        }
    }
    Some(m)
}
fn chord(code: u16) -> Vec<Item> {
    let base = if code & 0x1000 == 0 { 224 } else { 228 };
    let mods = (0..4)
        .filter(|i| code & (256 << i) != 0)
        .map(|i| base + i)
        .collect::<Vec<u8>>();
    mods.iter()
        .copied()
        .map(Item::Down)
        .chain([Item::Tap(code as u8)])
        .chain(mods.iter().rev().copied().map(Item::Up))
        .collect()
}
impl Editor {
    pub fn open_macro(&mut self, slot: usize) {
        self.navigate(Page::Macros);
        self.sequence = Selection {
            slot,
            ..Selection::default()
        };
    }
    fn select_step(&mut self, i: usize) {
        let s = &mut self.sequence;
        let items = sequence(&self.config.macros, s.slot);
        let Some(item) = items.get(i) else { return };
        s.index = Some(i);
        match item {
            Item::Text(value) => s.text = value.clone(),
            Item::Wait(ms) => s.delay = ms.to_string(),
            Item::Tap(key) | Item::Down(key) | Item::Up(key) => s.key = (*key).into(),
        }
        s.epoch += 1;
    }
    fn change_macro(
        &mut self,
        change: impl FnOnce(&mut Vec<Item>, Option<usize>) -> Option<usize>,
    ) {
        if self.busy {
            return;
        }
        let slot = self.sequence.slot;
        let mut items = sequence(&self.config.macros, slot);
        let current = self.sequence.index.filter(|&i| i < items.len());
        let next = change(&mut items, current);
        let mut macros = self.config.macros.clone();
        if !replace(&mut macros, slot, &items)
            || macros.bytes().len() + self.config.text_bytes() > SHARED
        {
            self.status = "Cannot store this sequence. Check its keys and available space.".into();
            return;
        }
        self.edit(|c| c.macros = macros);
        self.sequence.index = next.filter(|&i| i < sequence(&self.config.macros, slot).len());
        self.sequence.mode = Mode::Append;
    }
    fn insert_steps(&mut self, steps: Vec<Item>) {
        let mode = self.sequence.mode;
        self.change_macro(|items, index| {
            let pos = if mode == Mode::Append {
                items.len()
            } else {
                index.unwrap_or(items.len())
            };
            let end = pos + usize::from(mode == Mode::Replace && pos < items.len());
            let next = pos + steps.len() - 1;
            items.splice(pos..end, steps);
            Some(next)
        });
    }
}
pub fn timeline(ui: Ui, w: f64) {
    card(w, move || {
        let e = ui.get();
        let slot = e.sequence.slot;
        card_title(format!("Sequence {}", slot + 1));
        let used = e.config.macros.bytes().len();
        let free = CAPACITY
            .min(SHARED - e.config.text_bytes())
            .saturating_sub(used);
        wrap(move || {
            for i in 0..COUNT {
                chip((i + 1).to_string(), slot == i, move || {
                    ui.with_mut(|s| s.open_macro(i))
                });
            }
        });
        note(
            format!(
                "{} bytes used   ·   {free} free   ·   Shared with text",
                used - COUNT
            ),
            MUTED,
        );
        let items = sequence(&e.config.macros, slot);
        let selected = e.sequence.index.filter(|&i| i < items.len());
        let len = items.len();
        if items.is_empty() {
            note(
                "Add a key, a pause or US keyboard text to start this sequence.",
                MUTED,
            );
        } else {
            wrap(move || {
                let e = ui.get();
                for (i, item) in items.iter().enumerate() {
                    step(
                        i + 1,
                        item.icon(),
                        item.label(&e.config),
                        selected == Some(i),
                        move || ui.with_mut(|s| s.select_step(i)),
                    );
                }
            });
        }
        if let Some(i) = selected {
            wrap(move || {
                button("Earlier", false, i > 0, move || {
                    ui.with_mut(|s| {
                        s.change_macro(|v, index| {
                            let i = index?;
                            if i > 0 {
                                v.swap(i - 1, i);
                                Some(i - 1)
                            } else {
                                Some(i)
                            }
                        })
                    })
                });
                button("Later", false, i + 1 < len, move || {
                    ui.with_mut(|s| {
                        s.change_macro(|v, index| {
                            let i = index?;
                            if i + 1 < v.len() {
                                v.swap(i + 1, i);
                                Some(i + 1)
                            } else {
                                Some(i)
                            }
                        })
                    })
                });
                icon_text(
                    Look::Plain,
                    outlined::CONTENT_COPY_SVG,
                    "Duplicate",
                    true,
                    move || {
                        ui.with_mut(|s| {
                            s.change_macro(|v, index| {
                                let i = index?;
                                v.insert(i + 1, v[i].clone());
                                Some(i + 1)
                            })
                        })
                    },
                );
                icon_text(
                    Look::Plain,
                    outlined::DELETE_OUTLINE_SVG,
                    "Remove",
                    true,
                    move || {
                        ui.with_mut(|s| {
                            s.change_macro(|v, index| {
                                let i = index?;
                                v.remove(i);
                                None
                            })
                        })
                    },
                );
            });
        }
        let k = keymap::name(&e.config, isycat::board::DEFAULT.keys[0][e.key].code);
        let layer = keymap::layer(e.config.map.layers[e.layer].name);
        wrap(move || {
            button(
                format!("Assign to {k} · {layer}"),
                true,
                len > 0,
                move || {
                    ui.with_mut(|s| {
                        s.navigate(Page::Keymap);
                        s.assign(0x7700 + slot as u16)
                    })
                },
            );
            button("Clear steps", false, len > 0, move || {
                ui.with_mut(|s| {
                    s.change_macro(|items, _| {
                        items.clear();
                        None
                    })
                })
            });
        });
    });
}
pub fn actions(ui: Ui, w: f64) {
    card(w, move || {
        card_title("Edit sequence");
        let e = ui.get();
        let s = &e.sequence;
        let key = s.key;
        let mode = s.mode;
        if s.index.is_some() {
            let modes = [
                (Mode::Append, "Append"),
                (Mode::Before, "Insert before"),
                (Mode::Replace, "Replace"),
            ];
            group(
                modes
                    .iter()
                    .map(|(m, text)| (text.to_string(), mode == *m, true))
                    .collect(),
                move |i| ui.with_mut(|s| s.sequence.mode = modes[i].0),
            );
        }
        let label = keymap::name(&e.config, key);
        labelled("Key", move || {
            opener(
                wide(),
                label.clone(),
                format!("Choose key     {label}"),
                false,
                move || ui.with_mut(|s| s.pick(Target::Macro)),
            )
        });
        wrap(move || {
            button("Tap", false, true, move || {
                ui.with_mut(|s| s.insert_steps(chord(key)))
            });
            button("Press", false, key <= 255, move || {
                ui.with_mut(|s| s.insert_steps(vec![Item::Down(key as u8)]))
            });
            button("Release", false, key <= 255, move || {
                ui.with_mut(|s| s.insert_steps(vec![Item::Up(key as u8)]))
            });
        });
        note(
            "Tap a chord to press its modifiers, send the key and release the modifiers in reverse order.",
            MUTED,
        );
    });
    card(w, move || {
        card_title("Delay");
        let e = ui.get();
        let value = work_out(&e.sequence.delay, "ms")
            .map(f64::round)
            .filter(|v| (0. ..=9999.).contains(v))
            .map(|v| v as u16);
        let wrong = value.is_none() && !e.sequence.delay.is_empty();
        with_action(
            "Wait",
            move || {
                let e = ui.get();
                compost_ui::key(e.sequence.epoch, || {
                    written(
                        wide(),
                        "Milliseconds · 0 to 9999".into(),
                        e.sequence.delay.clone(),
                        "ms",
                        wrong,
                        move |v| ui.with_mut(|s| s.sequence.delay = v),
                    )
                });
            },
            move || {
                button("Add delay", false, value.is_some(), move || {
                    if let Some(ms) = value {
                        ui.with_mut(|s| s.insert_steps(vec![Item::Wait(ms)]))
                    }
                })
            },
        );
        note("0 to 9999 ms", if wrong { WARN } else { MUTED });
    });
    card(w, move || {
        card_title("Keyboard text");
        let e = ui.get();
        let text = Item::text(&e.sequence.text);
        let wrong = text.is_none() && !e.sequence.text.is_empty();
        with_action(
            "US keyboard text",
            move || {
                let e = ui.get();
                compost_ui::key(e.sequence.epoch, || {
                    text_input(
                        "US keyboard text",
                        e.sequence.text.clone(),
                        true,
                        move |v| ui.with_mut(|s| s.sequence.text = v),
                    )
                });
            },
            move || {
                let text = text.clone();
                button("Add text", false, text.is_some(), move || {
                    if let Some(t) = text.clone() {
                        ui.with_mut(|s| s.insert_steps(vec![t]))
                    }
                })
            },
        );
        if wrong {
            note("Use Type text for characters outside the US layout.", WARN);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn macro_chord_profile_and_undo() {
        let mut e = Editor::default();
        e.open_macro(2);
        e.insert_steps(chord(0x106));
        assert_eq!(
            e.config.macros.get(2).unwrap(),
            [1, 2, 224, 1, 1, 6, 1, 3, 224]
        );
        e.insert_steps(vec![Item::Wait(250), Item::Text("abc".into())]);
        let yaml = profiles::export(&e.config);
        assert_eq!(profiles::import(&yaml).unwrap().macros, e.config.macros);
        e.history(true);
        assert_eq!(sequence(&e.config.macros, 2), chord(0x106));
    }
    #[test]
    fn text_and_macros_cannot_exceed_shared_storage() {
        let mut e = Editor::default();
        e.insert_steps(vec![Item::Text("a".repeat(CAPACITY - COUNT))]);
        assert!(!e.changed());
        assert!(!e.status.is_empty());
    }
}

//! Transfer editable profiles between desktop and web. Volatile device state stays local.
use crate::descriptor::Device;
use isycat::{Config, KEYS, Text, protocol::LAYOUT_ID};
// Full YAML digest before v12 LED coordinates were added. Key IDs, layer
// names and matrix positions did not change.
const BEFORE_PIXELS: u32 = 2_702_821_852;
use yaml_rust::{Yaml, YamlEmitter, yaml::Hash};
type Result<T> = std::result::Result<T, String>;

trait Field {
    fn yaml(&self) -> Yaml;
    fn read(&mut self, src: &Yaml) -> Option<()>;
}
macro_rules! number {
    ($($t:ty),*) => { $(impl Field for $t{
        fn yaml(&self)->Yaml{Yaml::Integer(*self as i64)}
        fn read(&mut self,src:&Yaml)->Option<()>{*self=src.as_i64()?.try_into().ok()?;Some(())}
    })* };
}
number!(u8, u16, u32);
use isycat::typing::Host;
impl Field for Host {
    fn yaml(&self) -> Yaml {
        Yaml::String(
            match self {
                Host::Windows => "windows",
                Host::Linux => "linux",
                Host::Mac => "macos",
            }
            .into(),
        )
    }
    fn read(&mut self, src: &Yaml) -> Option<()> {
        *self = match src.as_str()? {
            "windows" => Host::Windows,
            "linux" => Host::Linux,
            "macos" => Host::Mac,
            _ => return None,
        };
        Some(())
    }
}
impl Field for keyboard_core::macros::Macros {
    fn yaml(&self) -> Yaml {
        crate::macro_editor::yaml(self)
    }
    fn read(&mut self, src: &Yaml) -> Option<()> {
        *self = crate::macro_editor::from_yaml(src)?;
        Some(())
    }
}
impl Field for bool {
    fn yaml(&self) -> Yaml {
        Yaml::Boolean(*self)
    }
    fn read(&mut self, src: &Yaml) -> Option<()> {
        *self = src.as_bool()?;
        Some(())
    }
}
impl<T: Field, const N: usize> Field for [T; N] {
    fn yaml(&self) -> Yaml {
        Yaml::Array(self.iter().map(Field::yaml).collect())
    }
    fn read(&mut self, src: &Yaml) -> Option<()> {
        let values = src.as_vec()?;
        if values.len() != N {
            return None;
        }
        for (t, v) in self.iter_mut().zip(values) {
            t.read(v)?
        }
        Some(())
    }
}
impl Field for Option<[u8; 3]> {
    fn yaml(&self) -> Yaml {
        self.map_or(Yaml::Null, |v| v.yaml())
    }
    fn read(&mut self, src: &Yaml) -> Option<()> {
        if src.is_null() {
            *self = None
        } else {
            self.get_or_insert([0; 3]).read(src)?
        }
        Some(())
    }
}
impl Field for isycat::EdgePaint {
    fn yaml(&self) -> Yaml {
        match self {
            Self::Empty => Yaml::Null,
            Self::Palette(i) => i.yaml(),
            Self::Custom(hsv) => hsv.yaml(),
        }
    }
    fn read(&mut self, src: &Yaml) -> Option<()> {
        *self = if src.is_null() {
            Self::Empty
        } else if let Some(i @ 1..=15) = src.as_i64() {
            Self::Palette(i as u8)
        } else {
            let mut hsv = [0; 3];
            hsv.read(src)?;
            Self::Custom(hsv)
        };
        Some(())
    }
}
impl Field for Text {
    fn yaml(&self) -> Yaml {
        Yaml::Array(vec![
            Yaml::String(self.plain().into()),
            Yaml::String(self.shift().into()),
        ])
    }
    fn read(&mut self, src: &Yaml) -> Option<()> {
        let [a, b] = src.as_vec()?.as_slice() else {
            return None;
        };
        *self = Text::new(a.as_str()?, b.as_str()?)?;
        Some(())
    }
}
impl Field for (u16, u16) {
    fn yaml(&self) -> Yaml {
        [self.0, self.1].yaml()
    }
    fn read(&mut self, src: &Yaml) -> Option<()> {
        let mut v = [0u16; 2];
        v.read(src)?;
        *self = v.into();
        Some(())
    }
}

/// A single list of fields drives both directions, including exact field counts.
#[derive(Default)]
struct Section<'a> {
    source: Option<&'a Yaml>,
    entries: Hash,
}
impl<'a> Section<'a> {
    fn put(&mut self, key: &str, value: Yaml) {
        self.entries.insert(Yaml::String(key.into()), value);
    }
    fn value(&mut self, key: &str, v: &mut impl Field) -> Result<()> {
        if let Some(source) = self.source {
            v.read(&source[key])
                .ok_or_else(|| format!("Invalid or missing {key}"))?;
        }
        self.put(key, v.yaml());
        Ok(())
    }
    fn child(
        &mut self,
        key: &str,
        visit: impl FnOnce(&mut Section<'a>) -> Result<()>,
    ) -> Result<()> {
        let mut child = Section {
            source: self.source.map(|src| &src[key]),
            ..Default::default()
        };
        visit(&mut child).map_err(|e| format!("{key} · {e}"))?;
        self.put(key, Yaml::Hash(child.entries));
        Ok(())
    }
}

fn profile(c: &mut Config, source: Option<&Yaml>, device: &Device) -> Result<Yaml> {
    let mut doc = Section {
        source,
        ..Default::default()
    };
    doc.put("profile", Yaml::Integer(1));
    doc.put("board", Yaml::String("drop-ctrl-v1".into()));
    doc.put(
        "layout",
        source.map_or_else(
            || isycat::persistence::LAYOUT.yaml(),
            |src| src["layout"].clone(),
        ),
    );
    doc.put("firmware", Yaml::String("isycat".into()));
    doc.child("layers", |d| {
        for (i, info) in c.map.layers.iter_mut().enumerate() {
            d.child(info.name, |l| {
                let mut parent = info.parent as u8;
                l.value("parent", &mut parent)?;
                info.parent = parent.into();
                l.value("fallback_modifiers", &mut info.fallback_mods)?;
                l.child("keys", |k| {
                    for key in KEYS {
                        let b = &mut c.map.keys[i][key.index];
                        k.value(key.id, &mut b.code)?;
                        if source.is_some() {
                            *b = isycat::binding(b.code)
                        }
                    }
                    Ok(())
                })
            })?;
        }
        Ok(())
    })?;
    doc.value("texts", &mut c.texts)?;
    if source.is_none_or(|src| !src["macros"].is_badvalue()) {
        doc.value("macros", &mut c.macros)?;
    }
    // Older v1 exports preceded these controls. Keep the firmware defaults for them.
    if source.is_none_or(|src| !src["altgr"].is_badvalue()) {
        doc.child("altgr", |d| {
            let s = &mut c.settings;
            d.value("enabled", &mut s.altgr_enabled)?;
            d.value("plain_ralt", &mut s.plain_ralt)?;
            d.value("extra", &mut s.altgr_extra)?;
            d.value("tap_ralt", &mut s.tap_ralt)
        })?;
    }
    doc.child("typing", |d| {
        if d.source.is_some_and(|s| s["host"].is_badvalue()) {
            c.timing.host = Host::Windows;
        } else {
            d.value("host", &mut c.timing.host)?;
        }
        d.value("key_ms", &mut c.timing.key_ms)?;
        d.value("confirm_ms", &mut c.timing.confirm_ms)?;
        d.value("restore_ms", &mut c.timing.restore_ms)
    })?;
    doc.child("behaviours", |d| {
        let s = &mut c.settings;
        if let Some(mask) = d.source.and_then(|src| src["groups"].as_i64()) {
            // Legacy profiles stored switches in v12 YAML order.
            if !(0..32).contains(&mask) {
                return Err("Invalid legacy remap mask".into());
            }
            d.put("groups", Yaml::Integer(mask));
            let original = [
                "ctrl_pgup_pgdn",
                "home_end",
                "ctrl_arrows",
                "alt_arrows",
                "tab_arrows",
            ];
            s.groups = device.behaviour.groups;
            for (i, key) in device.remap_names.iter().enumerate() {
                if let Some(old) = original.iter().position(|&n| n == key) {
                    s.groups = (s.groups & !(1 << i)) | (((mask as u32 >> old) & 1) << i);
                }
            }
        } else {
            d.child("groups", |groups| {
                if let Some(source) = groups.source {
                    if source.as_hash().is_none() {
                        return Err("Expected named remap switches".into());
                    }
                    s.groups = device.behaviour.groups;
                }
                for (i, key) in device.remap_names.iter().enumerate() {
                    if groups
                        .source
                        .is_some_and(|src| src[key.as_str()].is_badvalue())
                    {
                        continue;
                    }
                    let mut enabled = s.groups & (1 << i) != 0;
                    groups.value(key, &mut enabled)?;
                    s.groups = (s.groups & !(1 << i)) | (u32::from(enabled) << i);
                }
                Ok(())
            })?;
        }
        d.value("mask", &mut s.mask)?;
        d.value("hide", &mut s.hide)?;
        d.value("add_first", &mut s.add_first)?;
        d.value("dance", &mut s.dance)?;
        d.value("dance_ms", &mut s.dance_ms)?;
        d.value("tap_hold", &mut s.tap_hold)?;
        d.value("hold_ms", &mut s.hold_ms)?;
        d.value("interrupt_hold", &mut s.interrupt_hold)
    })?;
    doc.child("game", |d| {
        let g = &mut c.game;
        d.value("follow_num_lock", &mut g.follow)?;
        d.value("f1_swap", &mut g.swap)?;
        d.value("f1_target", &mut g.target)?;
        d.value("bypass", &mut g.bypass)?;
        d.value("led", &mut g.led)?;
        d.value("led_hsv", &mut c.light.game)
    })?;
    doc.child("device", |d| {
        if !d.source.is_some_and(|s| s["vbus_at_5v"].is_badvalue()) {
            d.value("vbus_at_5v", &mut c.vbus_at_5v)?;
            if !matches!(c.vbus_at_5v, 0 | 2200..=4095) {
                return Err("Expected a VBUS reference of 2200 to 4095 or zero.".into());
            }
        }
        d.value("extra_port", &mut c.extra_port)?;
        d.value("power_limit", &mut c.power_limit)?;
        d.value("nkro", &mut c.nkro)?;
        d.value("debounce_ms", &mut c.settings.debounce)
    })?;
    doc.child("lighting", |d| {
        let l = &mut c.light;
        d.value("effect", &mut l.effect)?;
        d.value("speed", &mut l.speed)?;
        // Version 1 profiles saved before the refresh slider used the board rate.
        if !d.source.is_some_and(|s| s["fps"].is_badvalue()) {
            d.value("fps", &mut c.fps)?;
            if !(10..=100).contains(&c.fps) {
                return Err("LED refresh must be 10 to 100 fps.".into());
            }
        }
        d.value("zone", &mut l.zone)?;
        d.value("hsv", &mut l.hsv)?;
        d.value("underglow", &mut l.under)?;
        d.value("under_hsv", &mut l.under_hsv)?;
        d.value("caps", &mut l.caps)?;
        d.value("scroll", &mut l.scroll)?;
        d.value("scroll_hsv", &mut c.scroll_hsv)?;
        d.value("indicators_over_off", &mut l.indicators_over_off)?;
        d.value("show_paint", &mut l.show_paint)?;
        d.value("palette", &mut c.palette)?;
        if d.source.is_some_and(|s| s["edge_paint"].is_badvalue()) {
            c.edge_paint.fill(isycat::EdgePaint::Empty);
        } else if d.source.is_some() || c.has_edge_paint() {
            d.value("edge_paint", &mut c.edge_paint)?;
        }
        d.child("paint", |p| {
            for key in KEYS {
                let i = key.index;
                let mut slot = c.paint_slots[i];
                if let Some(src) = p.source {
                    let val = &src[key.id];
                    if val.as_i64().is_some() {
                        slot.read(val).ok_or("Invalid palette number")?;
                        if !(1..=15).contains(&slot) {
                            return Err("Use palette slots 1 to 15".into());
                        }
                        c.paint[i] = Some(c.palette[slot as usize - 1]);
                    } else {
                        slot = 0;
                        c.paint[i]
                            .read(val)
                            .ok_or("Expected a palette number, HSV colour or null")?;
                    }
                    c.paint_slots[i] = slot;
                }
                p.put(
                    key.id,
                    if slot == 0 {
                        c.paint[i].yaml()
                    } else {
                        slot.yaml()
                    },
                );
            }
            Ok(())
        })
    })?;
    Ok(Yaml::Hash(doc.entries))
}

#[cfg(test)]
pub fn export(c: &Config) -> String {
    export_for(c, Device::offline())
}
pub fn export_for(c: &Config, device: &Device) -> String {
    let value = profile(&mut c.clone(), None, device).unwrap();
    let mut result = String::new();
    YamlEmitter::new(&mut result).dump(&value).unwrap();
    result.push_str("\n...\n");
    result
}
#[cfg(test)]
pub fn import(content: &str) -> Result<Config> {
    import_for(content, Device::offline())
}
pub fn import_for(content: &str, device: &Device) -> Result<Config> {
    let src = &crate::descriptor::document(content)?;
    if src["board"].as_str() != Some("drop-ctrl-v1")
        || ![isycat::persistence::LAYOUT, LAYOUT_ID, BEFORE_PIXELS]
            .iter()
            .any(|id| src["layout"] == id.yaml())
        || src["firmware"].as_str() != Some("isycat")
        || src["profile"].as_i64() != Some(1)
    {
        return Err("This profile is for a different board, layout, firmware or version.".into());
    }
    let mut c = Config::default();
    let known = profile(&mut c, Some(src), device)?;
    if !matches_profile(&known, src) {
        return Err("Unknown field in the profile.".into());
    }
    let bytes = c
        .encode()
        .ok_or("Text or numeric values exceed device limits.")?;
    Config::decode(&bytes).ok_or("Invalid parent, timing or lighting setting.".into())
}

// LinkedHashMap equality includes insertion order. YAML mapping order does
// not identify a key, a remap switch, or any other profile field.
fn matches_profile(a: &Yaml, b: &Yaml) -> bool {
    match (a, b) {
        (Yaml::Hash(a), Yaml::Hash(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, v)| b.get(k).is_some_and(|other| matches_profile(v, other)))
        }
        (Yaml::Array(a), Yaml::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| matches_profile(x, y))
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn groups_follow_names_across_reordering_and_pixel_changes() {
        let mut c = Config::default();
        c.settings.groups = 2;
        let mut text = export(&c);
        assert!(text.contains("home_end: true"));
        let mut device = Device::parse(&std::array::from_fn(|i| {
            isycat::descriptor(i as u8).unwrap().to_string()
        }))
        .unwrap();
        device.remap_names.swap(0, 1);
        assert_eq!(import_for(&text, &device).unwrap().settings.groups, 1);
        text = text.replace(
            &format!("layout: {}", isycat::persistence::LAYOUT),
            &format!("layout: {BEFORE_PIXELS}"),
        );
        let start = text.find("groups:").unwrap();
        let end = text.find("  mask:").unwrap();
        text.replace_range(start..end, "groups: 2\n");
        assert_eq!(import_for(&text, &device).unwrap().settings.groups, 1);
        assert!(import(&text.replace("groups: 2", "groups: 32")).is_err());
    }
    #[test]
    fn profile_round_trip() {
        let mut c = Config::default();
        c.texts[14] = Text::new("one:\n184 / 🐈\t\"å\"", "True").unwrap();
        c.texts[15] = Text::new("123", "...").unwrap();
        c.map.keys[1][22] = isycat::binding(0x7e1e);
        c.map.set_parent(4, 2);
        c.paint[26] = Some(c.palette[1]);
        c.paint_slots[26] = 2;
        c.paint[10] = Some([7, 9, 13]);
        c.edge_paint[0] = isycat::EdgePaint::Palette(2);
        c.edge_paint[31] = isycat::EdgePaint::Custom([7, 9, 13]);
        c.timing.key_ms = 17;
        c.timing.host = Host::Mac;
        c.fps = 52;
        c.vbus_at_5v = 2871;
        c.settings.altgr_enabled = false;
        c.settings.plain_ralt = false;
        c.settings.altgr_extra = false;
        c.settings.tap_ralt = true;
        let s = export(&c);
        assert!(s.ends_with("...\n"));
        assert_eq!(import(&s).unwrap(), c)
    }
    #[test]
    fn profile_legacy_refresh_and_bounds() {
        let c = Config::default();
        let s = export(&c);
        let field = format!("fps: {}", c.fps);
        assert_eq!(
            import(&s.replace("vbus_at_5v: 0", "")).unwrap().vbus_at_5v,
            0
        );
        assert!(import(&s.replace("vbus_at_5v: 0", "vbus_at_5v: 2199")).is_err());
        assert_eq!(
            import(&s.replace("host: windows", "")).unwrap().timing.host,
            Host::Windows
        );
        assert_eq!(
            import(&s.replace("host: windows", "host: linux"))
                .unwrap()
                .timing
                .host,
            Host::Linux
        );
        assert!(import(&s.replace("host: windows", "host: unknown")).is_err());
        assert!(s.contains(&field));
        assert_eq!(import(&s.replace(&field, "")).unwrap().fps, c.fps);
        for invalid in [0, 9, 101] {
            assert!(import(&s.replace(&field, &format!("fps: {invalid}"))).is_err());
        }
    }
    #[test]
    fn reject_other_board_cycles_unknown_fields_and_aliases() {
        let s = export(&Config::default());
        for v in [
            s.replace("drop-ctrl-v1", "other"),
            s.replace("parent: 0", "parent: 1"),
            s.replace("profile: 1", "profile: 1\nunknown: 9"),
            "---\na: &a [1]\nb: *a\n...\n".to_string(),
        ] {
            assert!(import(&v).is_err())
        }
    }
}

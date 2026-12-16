//! The v1 list is the dictionary of the immutable packed USB format. A
//! firmware rename changes the name saved in flash, never a VIA/HID offset.
use super::{Yaml, index, string};
use std::collections::{BTreeMap, BTreeSet};

const V1: [&str; 48] = [
    "matrix.debounce.time",
    "tap_hold.term",
    "tap_dance.pause.term",
    "type_text.windows.key_delay",
    "type_text.windows.num_lock.confirm_with_host",
    "type_text.windows.num_lock.restore_after",
    "tap_hold.1.tap",
    "tap_hold.1.hold",
    "tap_hold.2.tap",
    "tap_hold.2.hold",
    "tap_hold.3.tap",
    "tap_hold.3.hold",
    "tap_hold.4.tap",
    "tap_hold.4.hold",
    "tap_dance.pause.1",
    "tap_dance.pause.2",
    "custom.game.f1_target",
    "remaps.alt_mask_key",
    "lighting.effect",
    "lighting.speed",
    "lighting.zone",
    "lighting.underglow",
    "tap_hold.hold_when_other_key_pressed",
    "remaps.hide_until_released",
    "remaps.add_before_remove",
    "custom.usb.extra_port",
    "custom.usb.power_limit",
    "nkro",
    "custom.game.follow_num_lock",
    "custom.game.f1_swap",
    "custom.game.bypass",
    "custom.game.led",
    "lighting.indicators.scroll_lock.draw_over_zone_off",
    "lighting.paint.show",
    "lighting.color",
    "lighting.brightness",
    "lighting.underglow.colour",
    "lighting.underglow.brightness",
    "lighting.indicators.caps_lock",
    "lighting.indicators.scroll_lock",
    "custom.game.led_colour",
    "altgr.enabled",
    "altgr.plain_right_alt",
    "altgr.enable_extra_keys",
    "altgr.tap_alone",
    "lighting.fps",
    "type_text.host",
    "usb.vbus_at_5v",
];

#[derive(Default)]
struct Names(BTreeMap<u16, String>);
impl Names {
    fn key(&mut self, name: &str) -> u16 {
        assert!(!name.is_empty() && name.split('.').all(|s| !s.is_empty()));
        let id = name.bytes().fold(2166136261u32, |a, b| {
            (a ^ u32::from(b)).wrapping_mul(16777619)
        }) as u16;
        assert_ne!(id, 0, "zero is reserved for absent settings");
        if let Some(old) = self.0.insert(id, name.to_owned()) {
            assert_eq!(old, name, "settings storage key collision");
        }
        id
    }
}

fn value(y: &Yaml) -> u32 {
    if let Some(b) = y.as_bool() {
        return u32::from(b);
    }
    u32::try_from(index(y)).expect("expected an unsigned setting value")
}

fn conversion(y: &Yaml) -> (u32, u32, Vec<(u32, u32)>) {
    let params = y.as_hash().expect("expected multiply/divide or map");
    assert!(!params.is_empty());
    if let Some(map) = y["map"].as_hash() {
        assert_eq!(params.len(), 1, "map cannot be combined with scaling");
        assert!(!map.is_empty());
        let mut keys = BTreeSet::new();
        let pairs = map
            .iter()
            .map(|(from, to)| {
                let key = value(from);
                assert!(keys.insert(key), "duplicate source value");
                (key, value(to))
            })
            .collect();
        return (1, 1, pairs);
    }
    let mut mul = 1;
    let mut div = 1;
    for (name, n) in params {
        let factor = u32::try_from(index(n)).unwrap();
        assert_ne!(factor, 0, "expected a positive factor");
        match string(name) {
            "multiply" => mul = factor,
            "divide" => div = factor,
            _ => panic!("expected multiply, divide or map"),
        }
    }
    (mul, div, Vec::new())
}

pub(super) fn generate(f: &Yaml) -> String {
    let settings = &f["settings"];
    let version = u8::try_from(index(&settings["schema"])).unwrap();
    assert!(version > 0);
    let mut names = Names::default();
    let groups = f["remaps"]["groups"].as_hash().unwrap();
    let ids: Vec<_> = groups
        .keys()
        .map(|name| {
            let name = string(name);
            assert!(!name.contains('.'));
            names.key(name)
        })
        .collect();
    let mut fields = Names::default();
    let original = V1.map(|name| fields.key(name));
    let mut current = original;
    let migrations = settings["migrations"].as_hash().unwrap();
    assert_eq!(
        migrations.len(),
        usize::from(version - 1),
        "declare each settings migration"
    );
    let mut moves = Vec::new();
    let mut field_moves = Vec::new();
    let mut conversions = String::new();
    for v in 2..=version {
        let step = &migrations[&Yaml::Integer(i64::from(v))];
        let map = step.as_hash().unwrap();
        assert!(
            !map.is_empty()
                && map
                    .keys()
                    .all(|k| matches!(string(k), "rename" | "convert")),
            "expected rename or convert"
        );
        if !step["rename"].is_badvalue() {
            let rename = step["rename"].as_hash().unwrap();
            assert!(!rename.is_empty());
            let mut used = BTreeSet::new();
            for (from, to) in rename {
                let (from, to) = (string(from), string(to));
                assert!(used.insert(from) && used.insert(to), "overlapping renames");
                match (
                    from.strip_prefix("remaps.groups."),
                    to.strip_prefix("remaps.groups."),
                ) {
                    (Some(a), Some(b)) => {
                        assert!(!a.contains('.') && !b.contains('.'));
                        moves.push((v, names.key(a), names.key(b)));
                    }
                    (None, None) => {
                        let (a, b) = (fields.key(from), fields.key(to));
                        if let Some(i) = current.iter().position(|&id| id == a) {
                            assert!(
                                !current.contains(&b),
                                "rename would overwrite an existing setting"
                            );
                            current[i] = b;
                        }
                        field_moves.push((v, a, b));
                    }
                    _ => panic!("cannot rename across settings and remap groups"),
                }
            }
        }
        if !step["convert"].is_badvalue() {
            let convert = step["convert"].as_hash().unwrap();
            assert!(!convert.is_empty());
            for (name, rule) in convert {
                let id = fields.key(string(name));
                assert!(
                    current.contains(&id),
                    "unknown conversion target after renames"
                );
                let (mul, div, values) = conversion(rule);
                conversions += &format!("({v},{id},{mul},{div},&{values:?}),");
            }
        }
    }
    // Permit historical aliases, including chains, only if they resolve to
    // an actual current field. A typo must not silently discard a setting.
    for &(version, _, mut id) in &field_moves {
        for &(v, from, to) in &field_moves {
            if v > version && from == id {
                id = to;
            }
        }
        assert!(current.contains(&id), "unknown rename destination");
    }
    format!("pub const SETTINGS_SCHEMA:u8={version}; pub const REMAP_IDS:&[u16]=&{ids:?}; pub const RENAMES:&[(u8,u16,u16)]=&{moves:?};
    pub const V1_FIELDS:[u16;48]={original:?};pub const FIELD_IDS:[u16;48]={current:?};pub const FIELD_RENAMES:&[(u8,u16,u16)]=&{field_moves:?};
    pub const CONVERSIONS:&[crate::persistence::Conversion]=&[{conversions}];")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn schema(steps: &str) -> String {
        generate(&crate::parse(&format!(
            "---\nsettings:\n  schema: 2\n  migrations:\n    2:\n{steps}\nremaps: {{groups: {{home_end: {{}}}}}}\n..."
        )))
    }

    #[test]
    fn yaml_mixes_remap_and_scalar_rules() {
        let generated = schema(
            "      rename: {remaps.groups.old: remaps.groups.home_end, tap_hold.term: tap_hold.delay}\n      convert:\n        tap_hold.delay: {multiply: 2, divide: 3}\n        custom.game.led: {map: {false: true, true: false}}",
        );
        assert!(generated.contains(",2,3,&[]"));
        assert!(generated.contains("&[(0, 1), (1, 0)]"));
        let mut names = Names::default();
        assert!(generated.contains(&format!(
            "(2, {}, {})",
            names.key("tap_hold.term"),
            names.key("tap_hold.delay")
        )));
    }

    #[test]
    fn reject_ambiguous_or_invalid_migrations() {
        for step in [
            "rename: {tap_hold.term: lighting.speed}",
            "rename: {old: typo}",
            "rename: {remaps.groups.old: custom.game.led}",
            "convert: {typo: {multiply: 10}}",
            "convert: {lighting.speed: {divide: 0}}",
            "convert: {lighting.speed: {map: {}, multiply: 1}}",
            "convert: {lighting.speed: {map: {0: 2, false: 3}}}",
            "convert: {lighting.speed: {scale: 5}}",
            "delete: {lighting.speed: true}",
        ] {
            assert!(
                std::panic::catch_unwind(|| schema(&format!("      {step}"))).is_err(),
                "{step}"
            );
        }
    }
}

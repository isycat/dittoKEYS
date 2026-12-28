//! Replay the reference saved VIA matrix on v12 and the five-layer ARM builds.
//! The configurator importer and the historical four-layer digest must agree.
use crate::{Cpu, Machine, transfer::digest, usb};
use isycat::Config;
use std::collections::VecDeque;

type Raw = [u8; 32];
#[derive(Debug, Default)]
pub(super) struct Script(VecDeque<(Raw, Raw)>);

fn raw(bytes: &[u8]) -> Raw {
    let mut p = [0; 32];
    p[..bytes.len()].copy_from_slice(bytes);
    p
}

fn incompatible_exports(json: &str) -> [String; 2] {
    let mut doc: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!(doc["layers"].as_array().unwrap().len(), 4);
    let id = doc["vendorProductId"].take();
    doc["vendorProductId"] = 0.into();
    let foreign = doc.to_string();
    doc["vendorProductId"] = id;
    doc["layers"][0].as_array_mut().unwrap().pop().unwrap();
    [foreign, doc.to_string()]
}

fn saved(defaults: &Config) -> Config {
    let mut expected = defaults.clone();
    assert_eq!(expected.map.keys[2][0].code, 0x7c00);
    expected.map.keys[2][0] = isycat::binding(1);
    #[cfg(not(test))]
    if let Some(path) = std::env::var_os("CTRL_VIA_EXPORT") {
        use crate::via_layout;
        let json = std::fs::read_to_string(path).expect("read owner's v12 layout");
        let loaded = via_layout::import(&json, defaults).expect("compatible CTRL VIA export");
        assert_eq!(
            loaded.encode(),
            expected.encode(),
            "owner export differs from expected translated live matrix"
        );
        for invalid in incompatible_exports(&json) {
            assert!(via_layout::import(&invalid, defaults).is_err());
        }
        println!("Verified VIA export and rejected a foreign board and truncated matrix");
        return loaded;
    }
    expected
}

#[test]
fn malformed_fixtures_isolate_product_and_geometry_errors() {
    let valid =
        serde_json::json!({"vendorProductId": 81325778, "layers": vec![vec!["KC_A"; 88]; 4]});
    let [id, short] = incompatible_exports(&valid.to_string())
        .map(|s| serde_json::from_str::<serde_json::Value>(&s).unwrap());
    assert_eq!(id["vendorProductId"], 0);
    assert_eq!(id["layers"], valid["layers"]);
    assert_eq!(short["vendorProductId"], valid["vendorProductId"]);
    assert_eq!(short["layers"][0].as_array().unwrap().len(), 87);
}

#[test]
fn reconstructed_matrix_matches_pinned_export() {
    let mut script = Script::default();
    script.reference(&saved(&Config::default()));
    assert_eq!(script.len(), 3 + (352usize * 2).div_ceil(28));
}

impl Script {
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn front(&self) -> Option<&(Raw, Raw)> {
        self.0.front()
    }
    pub fn pop_front(&mut self) -> Option<(Raw, Raw)> {
        self.0.pop_front()
    }

    fn response(&mut self, request: &[u8], reply: &[u8]) {
        self.0.push_back((raw(request), raw(reply)));
    }
    fn echo(&mut self, request: &[u8], result: u8) {
        let mut expected = raw(request);
        expected[0] = result;
        self.response(request, &expected);
    }
    fn matrix(&mut self, bytes: &[u8], write: bool) {
        for (i, chunk) in bytes.chunks(28).enumerate() {
            let [hi, lo] = ((i * 28) as u16).to_be_bytes();
            let mut p = raw(&[if write { 0x13 } else { 0x12 }, hi, lo, chunk.len() as u8]);
            let mut expected = p;
            expected[4..4 + chunk.len()].copy_from_slice(chunk);
            if write {
                p = expected
            }
            self.response(&p, &expected);
        }
    }
    fn via(&mut self, config: &Config, write: bool) {
        let bytes: Vec<_> = config
            .map
            .keys
            .iter()
            .flatten()
            .flat_map(|key| key.code.to_be_bytes())
            .collect();
        self.matrix(&bytes, write);
        for (channel, id, value) in [
            (3, 1, config.light.hsv[2]),
            (3, 3, config.light.speed),
            (0, 59, (config.settings.hold_ms / 10) as u8),
            (0, 7, (config.settings.dance_ms / 10) as u8),
        ] {
            if write {
                self.echo(&[7, channel, id, value], 7)
            } else {
                self.response(&[8, channel, id], &[8, channel, id, value])
            }
        }
        if write {
            self.echo(&[9, 0], 9)
        }
    }
    fn snapshot(&mut self, config: &Config) {
        let bytes = config.encode().unwrap();
        let mut reply = raw(&[0xd2]);
        reply[2..6].copy_from_slice(&digest(&bytes));
        self.response(&[0xd2], &reply);
        self.chunks(&bytes, false);
    }
    fn chunks(&mut self, bytes: &[u8], write: bool) {
        if write {
            let mut begin = raw(&[0xd2, 1]);
            begin[2..14].copy_from_slice(b"dittoKEYS-v1");
            self.echo(&begin, 0xd2);
        }
        for (i, block) in bytes.chunks(28).enumerate() {
            let [lo, hi] = ((i * 28) as u16).to_le_bytes();
            let req = raw(&[if write { 0xd4 } else { 0xd3 }, lo, hi, block.len() as u8]);
            let mut full = req;
            full[4..4 + block.len()].copy_from_slice(block);
            self.response(if write { &full } else { &req }, &full);
        }
    }
    fn commit(&mut self, bytes: &[u8], base: &Config, reply: u8) {
        let mut req = raw(&[0xd5]);
        req[1..5].copy_from_slice(&digest(bytes));
        req[6] = 1;
        req[7..11].copy_from_slice(&digest(&base.encode().unwrap()));
        self.echo(&req, reply);
    }
    fn stage_paint(&mut self, current: &Config, painted: &Config) -> Raw {
        let before = current.encode().unwrap();
        let after = painted.encode().unwrap();
        let mut begin = raw(&[0xd2, 2]);
        begin[2..14].copy_from_slice(b"dittoKEYS-v1");
        let mut reply = begin;
        reply[2..6].copy_from_slice(&digest(&before));
        self.response(&begin, &reply);
        // The key, palette index and optional edge extension live far apart.
        let mut chunks = 0;
        for (i, (old, new)) in before.chunks(28).zip(after.chunks(28)).enumerate() {
            if old == new {
                continue;
            }
            let [lo, hi] = ((i * 28) as u16).to_le_bytes();
            let mut p = raw(&[0xd4, lo, hi, new.len() as u8]);
            p[4..4 + new.len()].copy_from_slice(new);
            self.echo(&p, 0xd4);
            chunks += 1;
        }
        assert!(chunks >= 3);
        let mut commit = raw(&[0xd8]);
        commit[1..5].copy_from_slice(&digest(&after));
        commit[6] = 1;
        commit[7..11].copy_from_slice(&digest(&before));
        commit
    }
    fn reference(&mut self, config: &Config) {
        let mut bytes = Vec::new();
        let mut hash = 2166136261u32;
        for layer in [0, 2, 3, 4] {
            for binding in config.map.keys[layer] {
                let old = match binding.code {
                    0x5221 => 0x7e08,
                    0x5222 => 0x5221,
                    other => other,
                };
                hash = (hash ^ u32::from(old)).wrapping_mul(16777619);
                bytes.extend_from_slice(&old.to_be_bytes());
            }
        }
        assert_eq!(hash, 3780272035, "historical 352-cell VIA digest changed");
        self.response(&[0x11], &[0x11, 4]);
        self.response(&[4, 1, 0, 0], &[4, 1, 0, 0, 0x7c, 0]);
        self.echo(&[5, 1, 0, 0, 0, 1], 5);
        self.matrix(&bytes, false);
    }
    pub fn new(qmk: bool, mode: &str, reboot: bool) -> Self {
        let mut s = Self::default();
        let defaults = Config::default();
        let mut target = saved(&defaults);
        if qmk {
            s.reference(&target);
            return s;
        }
        let (via, native) = match mode {
            "native" => (false, true),
            "via" => (true, false),
            "both-native" | "both-via" => (true, true),
            _ => panic!("expected CTRL_LIVE_LAYOUT=native, via, both-native or both-via"),
        };
        target.light.hsv[2] = 117;
        target.light.speed = 73;
        target.settings.hold_ms = 260;
        target.settings.dance_ms = 350;
        if !reboot {
            // Layer 5 and a chunk extending beyond byte 879 are invalid.
            s.echo(&[5, 5, 0, 0, 0, 5], 0xff);
            s.echo(&[0x13, 3, 111, 2, 0, 5], 0xff);
            s.echo(&[0xd2, 1, 0], 0xff);
            if !via {
                s.echo(&[5, 0, 3, 1, 0, 5], 0xff);
                s.echo(&[7, 3, 1, 90], 0xff);
            }
            if !native {
                let mut begin = raw(&[0xd2, 1]);
                begin[2..14].copy_from_slice(b"dittoKEYS-v1");
                s.echo(&begin, 0xff);
                s.echo(&[0xd4, 0, 0, 1, 90], 0xff);
                s.echo(&[0xd5], 0xff);
            } else {
                // A correct digest alone cannot authorize an invalid layer cycle.
                let mut invalid = target.encode().unwrap();
                invalid[5] = 1;
                s.chunks(&invalid, true);
                s.commit(&invalid, &defaults, 0xff);
                s.snapshot(&defaults);
            }
            if mode.ends_with("via") {
                s.via(&target, true);
            } else {
                let bytes = target.encode().unwrap();
                let mut before = defaults.clone();
                if via {
                    // A real intervening VIA edit must defeat a stale D5.
                    s.chunks(&bytes, true);
                    s.echo(&[7, 3, 3, 91], 7);
                    s.commit(&bytes, &defaults, 0xfd);
                    before.light.speed = 91;
                    s.snapshot(&before);
                }
                s.chunks(&bytes, true);
                s.commit(&bytes, &before, 0xd5);
            }
        }
        if mode == "both-native" {
            let mut current = target.clone();
            target.paint_slots[25] = 3;
            target.paint[25] = Some(target.palette[2]);
            target.edge_paint[0] = isycat::EdgePaint::Palette(3);
            target.edge_paint[31] = isycat::EdgePaint::Custom([77, 255, 190]);
            if !reboot {
                let stale = s.stage_paint(&current, &target);
                s.echo(&[7, 3, 3, 74], 7);
                s.echo(&stale, 0xfd);
                current.light.speed = 74;
                s.snapshot(&current);
            }
            target.light.speed = 74;
            if !reboot {
                let commit = s.stage_paint(&current, &target);
                s.echo(&commit, 0xd8);
            }
            // Expect the autosave to be pending right after D8, clear on reboot.
            let mut status = raw(&[0xd6]);
            status[28] = 7 | isycat::EDGE_PAINT;
            status[31] = u8::from(!reboot) << 6;
            s.response(&[0xd6], &status);
        }
        if via {
            s.via(&target, false)
        }
        if native {
            s.snapshot(&target)
        }
        s
    }
}

pub(super) fn qmk(cpu: &mut Cpu) {
    let m = cpu.get_data_mut();
    let now = m.elapsed_us();
    let t = m.usb.transfer.as_mut().unwrap();
    if let Some(req) = t.request(now) {
        let expected = t.script.as_ref().unwrap().front().unwrap().1;
        usb::qmk_exchange(cpu, req, expected);
        cpu.get_data_mut()
            .usb
            .transfer
            .as_mut()
            .unwrap()
            .reply(&expected);
    }
}

pub(super) fn keys(row: u32, ms: u64, start: u64) -> u8 {
    let Some(t) = ms.checked_sub(start) else {
        return 0;
    };
    match (row, t) {
        (5, 0..60) => 1 << 5, // Fn
        (0, 16..40) => 1,     // transparent Fn+Esc
        (3, 80..100) => 2,    // A
        _ => 0,
    }
}
pub(super) fn verify(m: &Machine) {
    let reports: Vec<_> = m.reports.iter().map(|p| p.1).collect();
    assert_eq!(
        reports,
        [
            [0, 0, 0x29, 0, 0, 0, 0, 0],
            [0; 8],
            [0, 0, 4, 0, 0, 0, 0, 0],
            [0; 8]
        ]
    );
}

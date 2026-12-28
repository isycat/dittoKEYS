//! A raw-HID host exercising either VIA or the native settings transaction.
//! Uses just the public byte format, independently of firmware internals.
const SIGNATURE: &[u8; 12] = b"dittoKEYS-v1";
const DOCS: [&[u8]; 5] = [
    include_bytes!("../../drop-ctrl-v1/board.yaml"),
    include_bytes!("../../drop-ctrl-v1/hardware_layout.yaml"),
    include_bytes!("../../isycat/keymap.yaml"),
    include_bytes!("../../drop-ctrl-v1/features.yaml"),
    include_bytes!("../../isycat/features.yaml"),
];
const SIZE: usize = 1952;
const KEY_A: usize = 3 + 5 * 2 + 2 * 25;
type Packet = [u8; 32];
pub(super) fn digest(bytes: &[u8]) -> [u8; 4] {
    bytes
        .iter()
        .fold(2166136261_u32, |v, b| {
            (v ^ u32::from(*b)).wrapping_mul(16777619)
        })
        .to_le_bytes()
}
#[derive(Debug)]
enum Step {
    Macro(crate::via_macro::Upload),
    ViaSet,
    ViaDefault,
    ViaRead,
    Info,
    Directory,
    Document(usize, usize),
    BeginRead,
    Read(usize),
    BeginWrite,
    Write(usize),
    Status,
    Commit,
    Done,
}
use Step::*;
#[derive(Debug)]
pub(super) struct Transfer {
    pub(super) script: Option<crate::live::Script>,
    step: Step,
    bytes: Vec<u8>,
    hash: [u8; 4],
    sent: usize,
    deadline: u64,
    pending: bool,
    stale: bool,
    cross: bool,
    pub(super) end_us: u64,
    pub(super) press_ms: u64,
}
impl Transfer {
    pub(super) fn live(qmk: bool, mode: &str, reboot: bool) -> Self {
        let script = crate::live::Script::new(qmk, mode, reboot);
        let mut t = Self::new(false, false, false, false);
        t.step = Done;
        t.press_ms = if qmk {
            400
        } else {
            script.len() as u64 * 2 + 60
        };
        t.end_us = (t.press_ms + 180) * 1000;
        // VIA saves and the combined build's D8 paint edit wait for idle time.
        if !qmk && (mode.ends_with("via") || mode == "both-native") && !reboot {
            t.end_us += 1_050_000;
        }
        t.script = Some(script);
        t
    }

    pub(super) fn new(via: bool, macros: bool, reboot: bool, cross: bool) -> Self {
        let (step, end_us, press_ms) = if macros {
            (
                Macro(crate::via_macro::Upload::new(reboot)),
                if reboot { 145_000 } else { 1_150_000 },
                40,
            )
        } else if cross && !via {
            // A VIA edit must appear in an independently fetched native snapshot.
            (Info, 155_000, 25)
        } else if reboot {
            (if via { ViaRead } else { Done }, 80_000, 25)
        } else if via {
            (
                if std::env::var_os("CTRL_DEFAULTS").is_some() || crate::storage::reclaim() {
                    ViaDefault
                } else {
                    ViaSet
                },
                1_150_000,
                40,
            )
        } else {
            (Info, 400_000, 355)
        };
        Self {
            script: None,
            step,
            bytes: vec![0; SIZE],
            hash: [0; 4],
            sent: 0,
            deadline: 5000,
            pending: false,
            stale: true,
            cross,
            end_us,
            press_ms,
        }
    }
    pub(super) fn request(&mut self, time: u64) -> Option<Packet> {
        if self.pending || self.deadline > time {
            return None;
        }
        let mut p = [0; 32];
        if let Some(script) = &self.script {
            p = script.front()?.0;
        } else {
            match self.step {
                Macro(upload) => p = upload.packet(),
                ViaSet => p[..6].copy_from_slice(&[5, 0, 3, 1, 0, 5]),
                ViaRead | ViaDefault => p[..4].copy_from_slice(&[4, 0, 3, 1]),
                Info => p[0] = 0xd0,
                Directory => p[0] = 0xd7,
                Document(section, offset) => {
                    p[0] = 0xd1;
                    p[1] = section as u8;
                    p[2..4].copy_from_slice(&(offset as u16).to_be_bytes());
                }
                Status => p[0] = 0xd6,
                BeginRead => p[0] = 0xd2,
                BeginWrite => {
                    p[0] = 0xd2;
                    p[1] = 1;
                    p[2..14].copy_from_slice(SIGNATURE);
                }
                Read(i) | Write(i) => {
                    let writing = matches!(self.step, Write(_));
                    p[0] = if writing { 0xd4 } else { 0xd3 };
                    p[1..3].copy_from_slice(&(i as u16).to_le_bytes());
                    let n = 28.min(SIZE - i);
                    p[3] = n as u8;
                    if writing {
                        p[4..4 + n].copy_from_slice(&self.bytes[i..i + n]);
                    }
                }
                Commit => {
                    p[0] = 0xd5;
                    p[1..5].copy_from_slice(&digest(&self.bytes));
                    p[6] = 1;
                    p[7..11].copy_from_slice(&self.hash);
                    // Offer one stale digest before committing against the true snapshot.
                    p[7] ^= u8::from(self.stale);
                }
                Done => return None,
            }
        }
        self.deadline = time + 1000;
        self.pending = true;
        self.sent += 1;
        Some(p)
    }
    pub(super) fn reply(&mut self, p: &[u8]) {
        assert!(self.pending);
        self.pending = false;
        if let Some(script) = &mut self.script {
            let (command, expected) = script.pop_front().unwrap();
            if command[0] == 0xd6 {
                // Uptime, ADC and power telemetry vary between frames.
                assert_eq!(p[0], 0xd6);
                assert_eq!(p[28] & 15, expected[28], "live edit capabilities");
                assert_eq!(p[31] & 0x70, expected[31], "live edit storage status");
                return;
            }
            assert_eq!(
                p, expected,
                "live layout transaction {} ({command:02x?})",
                self.sent
            );
            return;
        }
        self.step = match self.step {
            Macro(upload) => upload.reply(p).map_or(Done, Macro),
            ViaDefault => {
                assert_eq!(&p[..6], &[4, 0, 3, 1, 0, 6]);
                ViaSet
            }
            ViaSet => {
                assert_eq!(p[0], 5);
                ViaRead
            }
            ViaRead => {
                assert_eq!(&p[..6], &[4, 0, 3, 1, 0, 5]);
                Done
            }
            Info | Status => {
                let info = matches!(self.step, Info);
                assert_eq!(p[0], if info { 0xd0 } else { 0xd6 });
                assert_eq!(&p[1..13], SIGNATURE);
                assert_eq!(p[13], 1);
                assert_eq!(u16::from_le_bytes([p[18], p[19]]) as usize, SIZE);
                assert_eq!(p[20..24], digest(DOCS[1]));
                assert_eq!(p[28] & 7, 7, "macro, commit guard and live edit flags");
                if info { Directory } else { Commit }
            }
            Directory => {
                assert_eq!(&p[..2], &[0xd7, DOCS.len() as u8]);
                for (entry, doc) in p[2..].as_chunks::<6>().0.iter().zip(DOCS) {
                    assert_eq!(
                        usize::from(u16::from_le_bytes([entry[0], entry[1]])),
                        doc.len()
                    );
                    assert_eq!(entry[2..], digest(doc));
                }
                Document(0, 0)
            }
            Document(section, offset) => {
                let doc = DOCS[section];
                assert_eq!(&p[..2], &[0xd1, section as u8]);
                assert_eq!(usize::from(u16::from_be_bytes([p[2], p[3]])), offset);
                let n = 27.min(doc.len() - offset);
                assert_eq!(usize::from(p[4]), n);
                assert_eq!(p[5..5 + n], doc[offset..offset + n]);
                assert!(p[5 + n..].iter().all(|&b| b == 0));
                if offset == 0 {
                    Document(section, doc.len() - 13)
                } else if n != 0 {
                    Document(section, doc.len())
                } else if section + 1 < DOCS.len() {
                    Document(section + 1, 0)
                } else {
                    println!("Verified all five document hashes and first, final and EOF chunks");
                    BeginRead
                }
            }
            BeginRead => {
                assert_eq!(p[0], 0xd2);
                self.hash.copy_from_slice(&p[2..6]);
                Read(0)
            }
            Read(i) | Write(i) => {
                let n = 28.min(SIZE - i);
                assert_eq!(u16::from_le_bytes([p[1], p[2]]) as usize, i);
                assert_eq!(usize::from(p[3]), n);
                if matches!(self.step, Read(_)) {
                    assert_eq!(p[0], 0xd3);
                    self.bytes[i..i + n].copy_from_slice(&p[4..4 + n]);
                    if i + n < SIZE {
                        Read(i + n)
                    } else if self.cross {
                        assert_eq!(digest(&self.bytes), self.hash);
                        assert_eq!(&self.bytes[..3], b"DK\x01");
                        assert_eq!(
                            &self.bytes[KEY_A..KEY_A + 2],
                            &[5, 0],
                            "VIA edit lost on native reboot"
                        );
                        Done
                    } else {
                        assert_eq!(digest(&self.bytes), self.hash);
                        assert_eq!(&self.bytes[..3], b"DK\x01");
                        let initial = if std::env::var_os("CTRL_DEFAULTS").is_some()
                            || crate::storage::reclaim()
                        {
                            6
                        } else {
                            4
                        };
                        assert_eq!(&self.bytes[KEY_A..KEY_A + 2], &[initial, 0]);
                        self.bytes[KEY_A] = 5;
                        BeginWrite
                    }
                } else {
                    assert_eq!(p[0], 0xd4);
                    // Telemetry requests must leave the pending upload intact.
                    if i + n < SIZE { Write(i + n) } else { Status }
                }
            }
            BeginWrite => {
                assert_eq!(&p[..2], &[0xd2, 1]);
                Write(0)
            }
            Commit if self.stale => {
                assert_eq!(p[0], 0xfd, "stale settings were not rejected");
                self.stale = false;
                BeginWrite
            }
            Commit => {
                assert_eq!(p[0], 0xd5, "settings commit rejected");
                Done
            }
            Done => panic!("extra transfer reply"),
        };
    }
    pub(super) fn verify(&self) {
        if let Some(script) = &self.script {
            assert!(
                script.is_empty() && !self.pending,
                "{} live transactions remaining",
                script.len()
            );
        }
        assert!(
            matches!(self.step, Done),
            "incomplete transfer at {:?}",
            self.step
        );
        println!("{} raw HID settings transactions", self.sent);
        if self.cross {
            println!(
                "Verified persisted A → B through {} after a protocol change",
                if self.sent == 1 { "VIA" } else { "native" }
            );
        }
    }
}

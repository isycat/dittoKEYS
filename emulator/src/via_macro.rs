//! VIA guarded macro upload over the simulated raw endpoints.
//! Slot 0 sends Ctrl+C, waits 17 ms and types "Ab". Slot 1 crosses the
//! 28-byte packet boundary. The last six slots are empty.
const BUFFER: &[u8] =
    b"\x01\x02\xe0\x01\x01\x06\x01\x03\xe0\x01\x0417|Ab\0next-packet-test\0\0\0\0\0\0\0";
#[derive(Clone, Copy, Debug, Default)]
enum Stage {
    #[default]
    Count,
    Size,
    Guard,
    Write(usize),
    BeforeCommit,
    Commit,
    Read(usize),
    Bind,
    Lookup,
}
use Stage::*;
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Upload {
    stage: Stage,
    reboot: bool,
    capacity: usize,
}
impl Upload {
    pub(super) fn new(reboot: bool) -> Self {
        Self {
            reboot,
            ..Self::default()
        }
    }
    pub(super) fn packet(self) -> [u8; 32] {
        let mut p = [0; 32];
        match self.stage {
            Count => p[0] = 0x0c,
            Size => p[0] = 0x0d,
            Guard | Commit => {
                p[0] = 0x0f;
                p[1..3].copy_from_slice(&((self.capacity - 1) as u16).to_be_bytes());
                p[3] = 1;
                p[4] = if matches!(self.stage, Guard) { 0xff } else { 0 };
            }
            Write(i) | Read(i) => {
                let n = 28.min(BUFFER.len() - i);
                let writing = matches!(self.stage, Write(_));
                p[0] = if writing { 0x0f } else { 0x0e };
                p[1..3].copy_from_slice(&(i as u16).to_be_bytes());
                p[3] = n as u8;
                if writing {
                    p[4..4 + n].copy_from_slice(&BUFFER[i..i + n]);
                }
            }
            BeforeCommit => p[..4].copy_from_slice(&[0x0e, 0, 0, 8]),
            Bind => p[..6].copy_from_slice(&[5, 0, 3, 1, 0x77, 0]),
            Lookup => p[..4].copy_from_slice(&[4, 0, 3, 1]),
        }
        p
    }
    pub(super) fn reply(mut self, p: &[u8]) -> Option<Self> {
        let query = self.packet();
        assert_eq!(p[0], query[0], "unexpected reply at {:?}", self.stage);
        self.stage = match self.stage {
            Count => {
                assert_eq!(p[1], 8);
                Size
            }
            Size => {
                self.capacity = usize::from(u16::from_be_bytes([p[1], p[2]]));
                assert!((BUFFER.len() + 1..=480).contains(&self.capacity));
                if self.reboot { Read(0) } else { Guard }
            }
            Guard => Write(0),
            Write(i) => {
                if i + 28 < BUFFER.len() {
                    Write(i + 28)
                } else {
                    BeforeCommit
                }
            }
            BeforeCommit => {
                assert_eq!(&p[4..12], &[0; 8], "uncommitted macro became active");
                Commit
            }
            Commit => Read(0),
            Read(i) => {
                let n = usize::from(query[3]);
                assert_eq!(&p[..4], &query[..4]);
                assert_eq!(&p[4..4 + n], &BUFFER[i..i + n]);
                if i + n < BUFFER.len() {
                    Read(i + n)
                } else if self.reboot {
                    Lookup
                } else {
                    Bind
                }
            }
            Bind => Lookup,
            Lookup => {
                assert_eq!(&p[..6], &[4, 0, 3, 1, 0x77, 0]);
                return None;
            }
        };
        Some(self)
    }
}
pub(super) fn verify(m: &crate::Machine) {
    let chord = [
        (1, 0),
        (1, 6),
        (1, 0),
        (0, 0),
        (2, 4),
        (0, 0),
        (0, 5),
        (0, 0),
    ];
    assert_eq!(
        m.reports.len(),
        chord.len(),
        "unexpected macro output {:?}",
        m.reports
    );
    for ((_, packet), (mods, key)) in m.reports.iter().zip(chord) {
        assert_eq!(*packet, [mods, 0, key, 0, 0, 0, 0, 0]);
    }
    let delay = m.reports[4].0 - m.reports[3].0;
    assert!(
        (20_000..25_000).contains(&delay),
        "expected 5 ms spacing and a 17 ms delay, got {delay} µs"
    );
    println!("Macro 0 emitted Ctrl+C then Ab, delay including key spacing {delay} µs");
}

//! Physical key rollover while an AltGr letter is being typed. Compare
//! both the order of queued presses and continuity of an already held key.
use crate::{Machine, Packet, Scenario};

pub(super) const END_US: u64 = 900_000;
pub(super) const TRACE: &[(u32, u64, u64)] = &[
    // Press S and D before the Alt code has finished. Hold AltGr until
    // v12's blocking sender returns so the two scanners see the same chord.
    (44, 10, 94),
    (25, 24, 34),
    (26, 39, 114),
    (27, 45, 136),
    // Hold S across AltGr+O. Releasing and re-pressing S can type it twice.
    (26, 170, 306),
    (44, 190, 272),
    (65, 206, 245),
];
pub(super) const RELEASE_TRACE: &[(u32, u64, u64)] = &[
    (44, 10, 36),
    TRACE[1],
    TRACE[2],
    TRACE[3],
    TRACE[4],
    TRACE[5],
    TRACE[6],
];

fn expected(right_alt: bool) -> Vec<Packet> {
    let report = |mods, a, b| [mods, 0, a, b, 0, 0, 0, 0];
    let empty = [0; 8];
    let num = report(0, 0x53, 0);
    let s = 0x16;
    let d = 0x07;
    let mut packets = vec![num, empty];
    for (held, digits) in [(0, [0x62, 0x5a, 0x5a, 0x61]), (s, [0x62, 0x5a, 0x5c, 0x5e])] {
        // Alt+0229 (å), then Alt+0246 (ö) with S still in its first slot.
        packets.push(report(4, held, 0));
        for digit in digits {
            packets.push(if held == 0 {
                report(4, digit, 0)
            } else {
                report(4, held, digit)
            });
            packets.push(report(4, held, 0));
        }
        packets.push(report(0, held, 0));
        if held == 0 {
            if right_alt {
                packets.extend([report(64, 0, 0), report(64, s, 0), report(64, s, d)]);
            } else {
                packets.push(report(0, s, 0));
            }
            packets.extend([report(0, s, d), report(0, 0, d), empty, report(0, s, 0)]);
        }
    }
    packets.extend([empty, num, empty]);
    packets
}

pub(super) fn verify(m: &Machine) {
    let trace = std::env::var_os("CTRL_TRACE").is_some();
    let mut keys = [false; 2];
    let mut transitions = Vec::new();
    for &(us, packet) in &m.reports {
        if trace {
            println!("{us:7} us {packet:02x?}");
        }
        for (i, code) in [0x16, 0x07].into_iter().enumerate() {
            let pressed = packet[2..].contains(&code);
            if keys[i] != pressed {
                keys[i] = pressed;
                transitions.push((code, pressed));
            }
        }
    }
    println!("S and D transitions: {transitions:?}");
    assert_eq!(m.usb.lock_writes, 2);
    assert_eq!(m.usb.locks, 0);
    // v12 blocks while typing, then scans the S/D row before the AltGr row.
    // Rust can see a physical AltGr release before S/D. Compare against both
    // exact expected transcripts instead of ignoring modifier changes.
    let released = m.scenario == Scenario::TextRelease;
    if released || m.qmk || std::env::args_os().nth(2).is_none() {
        assert_eq!(
            transitions,
            [
                (0x16, true),
                (7, true),
                (0x16, false),
                (7, false),
                (0x16, true),
                (0x16, false)
            ]
        );
        let packets = expected(!released || m.qmk);
        assert_eq!(m.reports.len(), packets.len());
        for (i, ((_, packet), expected)) in m.reports.iter().zip(packets).enumerate() {
            assert_eq!(*packet, expected, "unexpected text rollover packet {i}");
        }
    }
}

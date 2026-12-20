//! Stop at the keyed SYSRESETREQ write or watchdog enable. No loader runs.
use crate::{Cpu, Scenario, usb, word};

pub(super) const WDT: u64 = 0x4000_2000;
const JUNE: &[u8] = b"v2.18Jun 22 2018 17:28:08";
const MARCH: &[u8] = b"v2.20 Mar 27 2019 10:04:47 [ctrl]";

#[derive(Default)]
pub(super) struct Watchdog {
    march: bool,
    sync: u8,
    writes: Vec<(u64, usize, u32)>,
    unsynced: bool,
}

impl Watchdog {
    pub(super) fn new(march: bool) -> Self {
        Self {
            march,
            ..Self::default()
        }
    }
}

pub(super) fn init(cpu: &mut Cpu) {
    // Both programs compare the version at the June loader's fixed offset.
    // Model a mismatching March string there, not a complete ROM dump.
    let version = if cpu.get_data().watchdog.march {
        MARCH
    } else {
        JUNE
    };
    cpu.mem_write(0x21a0, version).unwrap();
    // SAMD51 WDT reset defaults. Nonzero CONFIG and EWCTRL make
    // missing writes distinguishable from the requested eight cycles.
    cpu.mem_write(WDT, &[0, 0xbb, 0x0b]).unwrap();
}

pub(super) fn access(cpu: &mut Cpu, write: bool, address: u64, size: usize, value: u32) {
    let offset = address - WDT;
    let m = cpu.get_data_mut();
    if write {
        m.watchdog.unsynced |= m.watchdog.sync != 0;
        if m.watchdog.writes.len() < 6 {
            m.watchdog.writes.push((offset, size, value));
        }
        if offset == 0 {
            m.watchdog.sync = 2;
            if value & 2 != 0 {
                m.stop_at = m.count;
            }
        }
    } else if offset == 8 {
        // Keep SYNCBUSY.ENABLE asserted across two polls on disable.
        // This exercises the wait loop without claiming real clock timing.
        let flags = if m.watchdog.sync != 0 {
            m.watchdog.sync -= 1;
            2u32
        } else {
            0u32
        };
        cpu.mem_write(address, &flags.to_le_bytes()).unwrap();
    }
}

pub(super) const B_ONLY: &[(u32, u64, u64)] = &[
    (45, 85, 1550),
    (37, 110, 140),
    (37, 180, 650),
    (37, 690, 1250),
];

pub(super) const TRACE: &[(u32, u64, u64)] = &[
    (45, 85, 2250),   // Fn
    (0, 110, 140),    // Esc tap
    (0, 180, 730),    // Esc hold
    (37, 770, 800),   // B tap
    (37, 840, 1310),  // B just below the 500 ms threshold
    (37, 1350, 1910), // B held over the threshold and released
];

// v12 starts with QK_BOOT at Fn+Esc. The reference VIA export
// drop_ctrl_v1_isycat.layout.json changes only this position to KC_TRNS.
// Read both factory bindings, then use the firmware's own VIA callback to
// apply and check that one change for the shared replay.
const REPLIES: [[u8; 6]; 4] = [
    [4, 1, 0, 0, 0x7c, 0],
    [4, 1, 4, 5, 0x7e, 6],
    [5, 1, 0, 0, 0, 1],
    [4, 1, 0, 0, 0, 1],
];

pub(super) fn qmk(cpu: &mut Cpu) {
    let m = cpu.get_data();
    let n = m.usb.raw_count;
    if n >= REPLIES.len()
        || (m.scenario != Scenario::BootHold && n >= 2)
        || m.elapsed_us() < 5000 * (n as u64 + 1)
    {
        return;
    }
    let mut reply = [0; 32];
    reply[..6].copy_from_slice(&REPLIES[n]);
    let mut request = reply;
    if request[0] == 4 {
        request[4..6].fill(0);
    }
    cpu.get_data_mut().usb.raw_count += 1;
    usb::qmk_exchange(cpu, request, reply);
}

pub(super) fn verify(cpu: &Cpu) {
    let m = cpu.get_data();
    let us = m.elapsed_us();
    if m.watchdog.march {
        assert_eq!(
            word(cpu, 0x2001_fffc),
            0,
            "legacy reset cookie on March loader"
        );
        assert_eq!(word(cpu, 0xe000_ed0c), 0, "unexpected system reset request");
        // QMK clears WINDOW and PER separately. Rust writes CONFIG once.
        let expected: &[(u64, usize, u32)] = if m.qmk {
            &[(0, 1, 0), (1, 1, 0x0b), (1, 1, 0), (2, 1, 0), (0, 1, 2)]
        } else {
            &[(0, 1, 0), (1, 1, 0), (2, 1, 0), (0, 1, 2)]
        };
        assert_eq!(m.watchdog.writes, expected, "WDT programming sequence");
        assert!(
            !m.watchdog.unsynced,
            "changed WDT while ENABLE still synchronizing"
        );
        assert_eq!(cpu.mem_read_as_vec(WDT, 3).unwrap(), [2, 0, 0]);
        println!(
            "March 2019 [ctrl] watchdog armed for eight cycles. No June cookie or SYSRESETREQ."
        );
    } else {
        assert!(
            m.watchdog.writes.is_empty(),
            "unexpected WDT programming on June loader"
        );
        assert_eq!(
            word(cpu, 0x2001_fffc),
            0x3b9a_ca00,
            "missing June loader cookie"
        );
        assert_eq!(
            word(cpu, 0xe000_ed0c),
            0x05fa_0004,
            "no system reset request"
        );
    }
    if m.qmk {
        assert_eq!(
            m.usb.raw_count,
            if m.scenario == Scenario::BootHold {
                REPLIES.len()
            } else {
                2
            }
        );
    }
    if matches!(
        m.scenario,
        Scenario::BootFactory | Scenario::BootFactoryHold
    ) {
        assert!(m.reports.is_empty());
        let earliest = 110_000 + if m.qmk { 250_000 } else { 0 };
        assert!(
            (earliest..earliest + 15_000).contains(&us),
            "unexpected Fn+Esc reset at {us} us"
        );
        println!(
            "Factory keymap Fn+Esc requested loader reset {} us after press",
            us - 110_000
        );
        return;
    }
    if m.scenario == Scenario::BootB {
        assert!(m.reports.is_empty());
        verify_b(us, m.qmk, B_ONLY);
        return;
    }
    assert_eq!(m.reports.len(), 4, "expected two Esc presses and releases");
    for (i, onset) in [110_000, 140_000, 180_000, 730_000].into_iter().enumerate() {
        let (at, packet) = m.reports[i];
        assert!(
            (onset..onset + 12_000).contains(&at),
            "Esc report {i} at {at} us"
        );
        assert_eq!(
            packet,
            [0, 0, if i % 2 == 0 { 0x29 } else { 0 }, 0, 0, 0, 0, 0]
        );
    }
    println!("Saved layout Fn+Esc tap and hold sent Esc");
    verify_b(us, m.qmk, TRACE);
}

fn verify_b(us: u64, qmk: bool, trace: &[(u32, u64, u64)]) {
    // Both must wait for B release. QMK adds a 250 ms shutdown delay.
    let release = trace.last().unwrap().2 * 1000;
    let earliest = release + if qmk { 250_000 } else { 0 };
    assert!(
        (earliest..earliest + 15_000).contains(&us),
        "unexpected reset time {us} us, B released at {release} us"
    );
    println!(
        "Fn+B taps stayed silent, 560 ms Fn+B requested loader reset {} us after release",
        us - release
    );
}

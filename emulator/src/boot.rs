//! Stop at the keyed SYSRESETREQ write. No loader code runs.
use crate::{Cpu, Scenario, usb, word};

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

// v12 starts with QK_BOOT at Fn+Esc. The owner's VIA export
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

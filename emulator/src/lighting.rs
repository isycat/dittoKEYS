//! Compare VIA custom lighting through Rust endpoint banks and the v12
//! class receive callback. Capture the full strip, including hidden zones.
use crate::{Cpu, Machine, Reg, pwm};
pub(super) const SETUP_US: u64 = 100_000;
pub(super) const SETUP_PACKETS: usize = 8;
pub(super) const END_US: u64 = SETUP_US + 2_560_000;
pub(super) const TRACE: &[(u32, u64, u64)] = &[
    (25, 390, 415),  // Paint A, no HID keystroke.
    (0, 2490, 2515), // Paint Esc with the owner's lavender.
];
pub(super) fn locks(us: u64) -> u8 {
    if us >= SETUP_US + 2_460_000 {
        5
    } else if us >= SETUP_US + 220_000 {
        4
    } else {
        0
    }
}
pub(super) fn due(n: usize) -> u64 {
    COMMANDS[n].0 + if n < SETUP_PACKETS { 0 } else { SETUP_US }
}
// Timestamp, meaningful bytes of the VIA packet and expected GET value.
pub(super) const COMMANDS: &[(u64, [u8; 5], u8)] = &[
    // The v12 binary starts with factory defaults, whereas the owner's
    // profile is dark apart from Esc. Normalize both to the same gradient.
    (5_000, [7, 0, 1, 0, 0], 0),   // all zones
    (10_000, [7, 3, 2, 13, 0], 0), // cycle left/right
    (15_000, [7, 3, 4, 0, 255], 0),
    (20_000, [7, 3, 3, 127, 0], 0),
    (25_000, [7, 3, 1, 255, 0], 0),
    (30_000, [7, 0, 20, 1, 0], 0),   // clear paint
    (35_000, [7, 0, 21, 0, 255], 0), // red brush
    (40_000, [7, 0, 36, 255, 0], 0),
    (10_000, [8, 3, 3, 0, 0], 127),  // speed
    (20_000, [8, 0, 15, 0, 0], 128), // strip brightness
    (40_000, [7, 0, 1, 1, 0], 0),    // keys
    (105_000, [7, 0, 1, 2, 0], 0),   // underglow
    (175_000, [7, 0, 1, 3, 0], 0),   // off
    (240_000, [7, 0, 17, 1, 0], 0),  // brush 1 (red)
    (250_000, [7, 0, 19, 0, 0], 0),  // hide paint
    (260_000, [7, 0, 16, 1, 0], 0),  // paint mode reveals hidden paint
    (345_000, [7, 0, 16, 0, 0], 0),
    (410_000, [7, 0, 19, 1, 0], 0), // show paint even with zone off
    (480_000, [7, 0, 1, 2, 0], 0),
    (490_000, [7, 0, 13, 1, 0], 0), // own colour
    (550_000, [7, 0, 14, 21, 96], 0),
    (620_000, [7, 0, 13, 2, 0], 0),   // breathe
    (900_000, [7, 0, 13, 3, 0], 0),   // rainbow
    (1_120_000, [7, 0, 13, 4, 0], 0), // underglow off
    (1_200_000, [7, 0, 1, 0, 0], 0),  // all
    (1_240_000, [7, 0, 14, 170, 255], 0),
    (1_250_000, [7, 0, 15, 255, 0], 0),
    (1_260_000, [7, 0, 13, 2, 0], 0), // blue breathing, infer phase from keys
    (2_260_000, [7, 0, 20, 1, 0], 0),
    (2_270_000, [7, 0, 13, 0, 0], 0),
    (2_280_000, [7, 3, 2, 1, 0], 0),
    (2_290_000, [7, 3, 4, 251, 251], 0),
    (2_300_000, [7, 3, 3, 0, 0], 0),
    (2_310_000, [7, 3, 1, 0, 0], 0),
    (2_320_000, [7, 0, 21, 176, 186], 0),
    (2_330_000, [7, 0, 66, 147, 221], 0),
    (2_340_000, [7, 0, 67, 255, 0], 0),
    (2_350_000, [7, 0, 16, 1, 0], 0),
    (2_430_000, [7, 0, 16, 0, 0], 0),
];
pub(super) fn packet(n: usize) -> [u8; 32] {
    let mut p = [0; 32];
    p[..5].copy_from_slice(&COMMANDS[n].1);
    p
}
pub(super) fn reply(n: usize) -> [u8; 32] {
    let mut p = packet(n);
    if p[0] == 8 {
        p[3] = COMMANDS[n].2;
    }
    p
}
pub(super) fn qmk(cpu: &mut Cpu) {
    let m = cpu.get_data_mut();
    let us = m.elapsed_us();
    let benchmark = m.scenario == crate::Scenario::Bench;
    if !benchmark && m.usb.locks != locks(us) {
        m.usb.locks = locks(us);
        m.usb.due = Some(m.time_us());
    }
    let n = m.usb.raw_count;
    if n == COMMANDS.len() || benchmark && n == SETUP_PACKETS || us < due(n) {
        return;
    }
    m.usb.raw_count += 1;
    // v12 udi_hid_raw_report_rcvd(status=OK, nb_rcvd=32, ep unused)
    // receives into 0x200023a0. Check the callback and its literal first.
    assert_eq!(
        cpu.mem_read_as_vec(0xd04c, 8).unwrap(),
        [0x20, 0xb9, 0x20, 0x29, 2, 0xd1, 2, 0x48]
    );
    assert_eq!(crate::word(cpu, 0xd05c), 0x200023a0);
    let mut request = packet(n);
    let mut expected = reply(n);
    // v12 starts at full intensity. A VIA write of 255 actually reduces
    // brightness one step. Read back the factory value instead.
    if n < SETUP_PACKETS && request[..3] == [7, 3, 1] {
        request[0] = 8;
        request[3] = 0;
        expected[0] = 8;
    }
    cpu.mem_write(0x200023a0, &request).unwrap();
    let ctx = cpu.context_init().unwrap();
    cpu.get_data_mut().irq_deadline = cpu.get_data().count + 100_000;
    cpu.reg_write(Reg::R0, 0).unwrap();
    cpu.reg_write(Reg::R1, 32).unwrap();
    cpu.reg_write(Reg::R2, 0).unwrap();
    cpu.reg_write(Reg::LR, 0x1001).unwrap();
    cpu.emu_start(0xd04d, 0x1000, 0, 0).unwrap();
    assert_eq!(cpu.reg_read(Reg::PC).unwrap(), 0x1000);
    assert_eq!(cpu.mem_read_as_vec(0x200023a0, 32).unwrap(), expected);
    cpu.context_restore(&ctx).unwrap();
    cpu.get_data_mut().irq_deadline = 0;
}

// v12 piecewise sine coefficients at 0xf97c. Reconstruct the expected
// result with a floating point CIE L* conversion on the emulator host.
fn breathing(phase: u8) -> u8 {
    let x = if phase & 64 == 0 {
        phase & 63
    } else {
        63 - (phase & 63)
    };
    let (base, slope) = [(0, 49), (49, 41), (90, 27), (117, 10)][usize::from(x >> 4)];
    let step = i32::from(x & 15) + i32::from(phase & 64 != 0);
    let wave = base + slope * step / 16;
    let v = if phase & 128 == 0 {
        127 + wave
    } else {
        127 - wave
    };
    let l = f64::from(v) * 100.0 / 255.0;
    let power = if l <= 8.0 {
        l / 903.3
    } else {
        ((l + 16.0) / 116.0).powi(3)
    };
    (power * 255.0).ceil() as u8
}
pub(super) fn verify(m: &Machine) {
    let gap = m.scans.windows(2).max_by_key(|s| s[1] - s[0]).unwrap();
    println!(
        "Longest lighting scan interval {} µs at {} µs",
        (gap[1] - gap[0]) / m.rate,
        (gap[0] - m.epoch) / m.rate
    );
    assert_eq!(m.usb.raw_count, COMMANDS.len());
    assert_eq!(m.usb.lock_writes, 2);
    assert!(
        m.reports.is_empty() && m.consumer.is_empty(),
        "paint generated HID input"
    );
    let dark = [0; 3];
    let red = [255, 0, 0];
    let mut verified = [0; 14];
    for (timestamp, colors) in m.pwm.frames() {
        let Some(us) = timestamp.checked_sub(SETUP_US) else {
            continue;
        };
        let (keys, strip) = colors.split_at(87);
        let all = |c| strip.iter().all(|&rgb| rgb == c);
        if us >= 245_000 {
            assert_eq!(keys[14], red, "Scroll Lock at {us}");
        }
        if (435_000..2_260_000).contains(&us) {
            assert_eq!(keys[51], red, "painted A at {us}");
        }
        // Skip transition frames, since each firmware renders in batches.
        let step = match us / 1000 {
            65..=100 => {
                assert!(all(dark) && keys.iter().all(|&c| c != dark));
                0
            }
            130..=170 => {
                assert!(keys.iter().all(|&c| c == dark) && strip.iter().all(|&c| c != dark));
                1
            }
            200..=219 => {
                assert!(colors.iter().all(|&c| c == dark));
                2
            }
            245..=285 | 370..=405 => {
                assert_eq!(colors.iter().filter(|&&c| c != dark).count(), 1);
                3
            }
            315..=344 | 435..=475 => {
                assert_eq!(keys[51], red);
                assert_eq!(colors.iter().filter(|&&c| c != dark).count(), 2);
                4
            }
            515..=545 => {
                assert!(all([0, 0, 48]));
                5
            }
            575..=615 => {
                assert!(all([48, 38, 29]));
                6
            }
            650..=895 => {
                assert!(all(strip[0]) && strip[0][0] < 48);
                7
            }
            925..=1115 => {
                let matches = (0u8..=255).any(|p| {
                    strip.iter().enumerate().all(|(i, &c)| {
                        let hue = p.wrapping_add(i as u8 * 8);
                        c == pwm::wheel(hue).map(|v| (((u16::from(v) + 1) * 48) >> 8) as u8)
                    })
                });
                assert!(matches, "wrong strip rainbow at {us}");
                8
            }
            1145..=1195 => {
                assert!(all(dark));
                9
            }
            1225..=1255 => {
                assert!(all(dark) && keys.iter().all(|&c| c != dark));
                10
            }
            1300..=2259 => {
                let phase = pwm::phase(us, &colors);
                assert!(all([0, 0, breathing(phase)]), "breathing at {us}");
                11
            }
            2420..=2459 | 2490.. => {
                let active = us >= 2_490_000;
                assert_eq!(keys[0], pwm::ESC, "painted Esc at {us}");
                assert_eq!(
                    keys[1],
                    if active { pwm::GAME } else { dark },
                    "game indicator at {us}"
                );
                assert_eq!(
                    colors.iter().filter(|&&c| c != dark).count(),
                    2 + usize::from(active)
                );
                12 + usize::from(active)
            }
            _ => continue,
        };
        verified[step] += 1;
    }
    assert!(
        verified.iter().all(|&v| v > 0) && verified[11] >= 80,
        "missing lighting steps {verified:?}"
    );
    println!(
        "{} VIA transactions. Verified zones, Scroll Lock, active and hidden paint, personal Esc and F1, strip colours and {} blue breathing frames",
        COMMANDS.len(),
        verified[11]
    );
}

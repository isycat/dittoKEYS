//! Execute the personal AK820 Pro Cortex-M0 link checks using the common
//! integer Thumb interpreter. Only peripherals exercised here are modeled.
use ctrl_emulator::cpu::{Cpu, On, Reg, Rights};
use std::collections::VecDeque;

const RAM: u64 = 0x2000_0000;
const A: u64 = 0x4004_4000;
const B: u64 = A + 0x2000;
const C: u64 = A + 0x4000;
const D: u64 = A + 0x6000;
const ASSETS: usize = 0xce_0000;
const END: usize = 4100;
const CONNECTED: [u8; 6] = [0x5b, 0x32, 0x8d, 0x5a, 1, 0x5b];
const STROBE: [(u64, u32); 6] = [(B, 14), (B, 15), (B, 19), (D, 19), (A, 19), (A, 18)];
type Board = Cpu<Trace>;

#[derive(Default)]
struct Trace {
    ticks: u32,
    millis: u32,
    row: Option<usize>,
    scans: usize,
    uart: bool,
    rx: VecDeque<u8>,
    tx: Vec<u8>,
    keyboard: Vec<(u8, u8)>,
    consumer: Vec<u16>,
    profiles: Vec<u8>,
    ack: usize,
    spi1: Vec<u8>,
    dump: Vec<u8>,
    pixels: Vec<u8>,
    commands: Vec<Vec<u8>>,
    data: bool,
    lcd_cs: bool,
    lit: bool,
    min_sp: u64,
}

fn load(cpu: &mut Board, elf: &[u8]) -> u64 {
    let dword = |i: usize| u32::from_le_bytes(elf[i..i + 4].try_into().unwrap()) as usize;
    let half = |i: usize| u16::from_le_bytes(elf[i..i + 2].try_into().unwrap()) as usize;
    assert_eq!(&elf[..6], b"\x7fELF\x01\x01");
    assert_eq!(half(18), 40);
    cpu.mem_map(0, 128 * 1024, Rights::READ_EXECUTE);
    cpu.mem_map(RAM, 32 * 1024, Rights::READ_WRITE);
    for i in 0..half(44) {
        let p = dword(28) + i * half(42);
        if dword(p) != 1 {
            continue;
        }
        let off = dword(p + 4);
        let vma = dword(p + 8);
        let lma = dword(p + 12);
        let len = dword(p + 16);
        if vma >= RAM as usize {
            assert!(vma + dword(p + 20) <= 0x2000_6000);
        }
        if len > 0 {
            assert!(lma + len <= 128 * 1024);
            cpu.mem_write(lma as u64, &elf[off..off + len]).unwrap();
        }
    }
    let vectors = cpu.mem_read_as_vec(0, 192).unwrap();
    let sp = u32::from_le_bytes(vectors[..4].try_into().unwrap());
    assert_eq!(sp, 0x2000_8000);
    let reset = u32::from_le_bytes(vectors[4..8].try_into().unwrap());
    assert_eq!(reset as usize, dword(24));
    assert_eq!(reset & 1, 1);
    cpu.set_reg(Reg::Sp, sp.into());
    cpu.get_data_mut().min_sp = sp.into();
    reset.into()
}

fn radio(t: &mut Trace, b: u8) {
    t.tx.push(b);
    let kind = t.tx[0];
    let size = match kind {
        0x61 | 0xa6 => 3,
        0xa1 => 10,
        0xa3 => 4,
        _ => panic!("unknown command {kind:x}"),
    };
    if t.tx.len() < size {
        return;
    }
    let msg = std::mem::take(&mut t.tx);
    if kind == 0x61 {
        assert_eq!(msg, [0x61, 13, 10]);
        t.ack += 1;
        return;
    }
    assert_eq!(
        msg[size - 1],
        msg[..size - 1].iter().copied().fold(0u8, u8::wrapping_add)
    );
    t.rx.extend([0x61, 13, 10]);
    match kind {
        0xa6 => {
            t.profiles.push(msg[1]);
            // Hold the second profile in Linking while the first key
            // arrives. All other profiles immediately report Num Lock on.
            if msg[1] != b'2' {
                t.rx.extend(CONNECTED);
            }
        }
        0xa1 => {
            assert_eq!(msg[2], 0);
            assert_eq!(&msg[4..9], &[0; 5]);
            t.keyboard.push((msg[1], msg[3]));
        }
        0xa3 => t.consumer.push(u16::from_le_bytes([msg[1], msg[2]])),
        _ => unreachable!(),
    }
}

fn level(t: &mut Trace, port: u64, value: u32, high: bool) {
    if let Some(i) = STROBE
        .iter()
        .position(|&(p, n)| p == port && value == 1 << n)
    {
        if !high {
            assert!(t.row.replace(i).is_none());
            if i == 0 {
                t.scans += 1;
                if t.scans == 420 {
                    assert_eq!(t.profiles, b"12");
                    assert_eq!(t.keyboard.len(), 12);
                    t.rx.extend(CONNECTED);
                }
            }
        } else if let Some(selected) = t.row.take() {
            assert_eq!(selected, i);
        }
    }
    match (port, value.trailing_zeros()) {
        (D, 14) => t.data = high,
        (B, 8) => t.lcd_cs = !high,
        (A, 13) if !high => t.spi1.clear(),
        (A, 16) => t.lit = high,
        _ => {}
    }
}

fn matrix(t: &Trace, port: u64) -> u32 {
    let mut high = u32::MAX;
    if port == B {
        let slider = if t.scans < 3930 { 12 } else { 13 };
        high &= !((1 << 1) | (1 << slider));
    } // Windows, Bluetooth then dongle
    let Some(row) = t.row else {
        return high;
    };
    let n = t.scans;
    let mut key = |pressed: bool, r: usize, p: u64, bit: u32| {
        if pressed && row == r && port == p {
            high &= !(1 << bit);
        }
    };
    key((5..35).contains(&n), 0, A, 4); // Esc
    key((65..105).contains(&n), 5, C, 5); // AltGr
    key((66..100).contains(&n), 3, A, 5); // A
    key((180..210).contains(&n) || (240..270).contains(&n), 0, C, 9); // knob twice
    key((320..370).contains(&n), 5, C, 6); // Fn
    key((325..360).contains(&n), 2, C, 0); // W
    // Keep AltGr held through ten taps of A, straddling a reconnect.
    key((380..785).contains(&n), 5, C, 5);
    key((385..785).contains(&n) && (n - 385) % 40 < 20, 3, A, 5);
    key((1200..3870).contains(&n), 5, C, 6); // Fn
    key((1210..3860).contains(&n), 2, A, 5); // long Q then release to pair
    key((4000..4030).contains(&n), 0, A, 4); // Esc over the dongle
    high
}

fn model(cpu: &mut Board) {
    for addr in [
        0x4001_c000,
        0x4004_2000,
        A,
        B,
        C,
        D,
        0x4005_4000,
        0x4005_8000,
        0x4005_e000,
        0x4006_0000,
        0x4006_2000,
        0xe000_e000,
    ] {
        cpu.mem_map(addr, 4096, Rights::READ_WRITE);
    }
    cpu.hook_memory(On::Both, 0x4000_0000..=0xefff_ffff, |cpu, op| {
        let addr = op.address;
        let t = cpu.get_data_mut();
        if op.write {
            match addr {
                0x4006_2000 => assert!(matches!(op.value, 0x5afa_0039 | 0x5afa_0029)),
                0x4006_0004 => assert_eq!(op.value, 0x8002),
                0x4004_2008 => assert_eq!(op.value, 0xf00),
                0x4004_2010 => assert!(matches!(op.value, 0x3f | 0x753f)),
                0x4005_4030 => t.uart = op.value == 0xc1,
                0x4005_4000 if t.uart => radio(t, op.value as u8),
                0x4005_4000 => assert_eq!(op.value, 26),
                0x4005_801c => {
                    if t.spi1.is_empty() {
                        assert_eq!(op.value, 3, "only external flash reads expected");
                    }
                    t.spi1.push(op.value as u8);
                }
                0x4001_c01c => {
                    assert!(t.lcd_cs);
                    let b = op.value as u8;
                    if !t.data {
                        t.commands.push(vec![b]);
                    } else if t.commands.last().unwrap()[0] == 0x2c {
                        t.pixels.push(b);
                    } else {
                        t.commands.last_mut().unwrap().push(b);
                    }
                }
                a if (A..D + 0x100).contains(&a) && matches!(a & 0xff, 0x24 | 0x28) => {
                    level(t, a & !0xff, op.value, a & 0xff == 0x24)
                }
                _ => {}
            }
            return;
        }
        let v = match addr {
            0x4006_0008 => 0x40,
            0x4006_000c => 0x44,
            0xe000_e010 | 0xe000_e018 => {
                // Advance virtual time by 10 µs per timer sample. This
                // interpreter counts instructions, not hardware clock cycles.
                t.ticks += 480;
                if addr == 0xe000_e018 {
                    47_999 - t.ticks % 48_000
                } else {
                    let old = t.millis;
                    t.millis = t.ticks / 48_000;
                    5 | (u32::from(old != t.millis) << 16)
                }
            }
            0x4005_4014 => 32 | u32::from(!t.rx.is_empty()),
            0x4005_4000 => u32::from(t.rx.pop_front().unwrap()),
            0x4005_801c if t.spi1.len() > 4 => {
                let f = &t.spi1;
                let base = u32::from_be_bytes([0, f[1], f[2], f[3]]) as usize;
                u32::from(t.dump[base - ASSETS + f.len() - 5])
            }
            0x4001_c00c | 0x4005_800c => 0,
            A | B | C | D => matrix(t, addr),
            _ => return,
        };
        cpu.mem_write(addr, &v.to_le_bytes()).unwrap();
    });
    cpu.hook_code(None, |cpu| {
        let sp = cpu.reg(Reg::Sp);
        let t = cpu.get_data_mut();
        t.min_sp = t.min_sp.min(sp);
        if t.scans >= END {
            cpu.stop();
        }
    });
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("path to the personal AK820 Pro example ELF");
    let v2 = std::env::args().any(|a| a == "--v2");
    let mut dump = vec![0; 4096 + 32768];
    dump[..6].copy_from_slice(b"AKAS\x01\x01");
    dump[8..24].copy_from_slice(&[6, 0, 0, 16, 0, 0, 128, 0, 128, 0, 0, 0, 0, 1, 0, 0]);
    for (i, b) in dump[4096..].iter_mut().enumerate() {
        *b = i as u8;
    }
    let mut cpu = Cpu::new(Trace {
        dump,
        ..Default::default()
    });
    let reset = load(&mut cpu, &std::fs::read(path).unwrap());
    model(&mut cpu);
    let result = cpu.run(reset, u64::MAX, Some(80_000_000));
    let t = cpu.get_data();
    assert!(
        result.is_ok() && t.scans == END,
        "{result:?} PC={:08x}, scans={}, pixels={}, time={}",
        cpu.reg(Reg::Pc),
        t.scans,
        t.pixels.len(),
        t.millis
    );
    assert!(t.lit);
    assert_eq!(t.pixels.len(), 32768);
    assert!(
        t.pixels
            .iter()
            .enumerate()
            .all(|(i, &b)| b == (i as u8 ^ 1))
    );
    assert_eq!(t.commands.iter().any(|c| c == &[0x21]), v2);
    assert!(
        t.commands
            .contains(&vec![0x36, if v2 { 0x68 } else { 0xa8 }])
    );
    assert_eq!(t.profiles, b"121Q0");
    assert_eq!(t.ack, 5);
    assert_eq!(t.consumer, [0xb5, 0]);
    let alt_0229 = [
        (4, 0),
        (4, 0x62),
        (4, 0),
        (4, 0x5a),
        (4, 0),
        (4, 0x5a),
        (4, 0),
        (4, 0x61),
        (4, 0),
        (0, 0),
    ];
    let mut expected = vec![(0, 0x29), (0, 0)];
    for _ in 0..11 {
        expected.extend(alt_0229);
    }
    expected.extend([(0, 0x29), (0, 0)]);
    assert_eq!(t.keyboard, expected);
    println!(
        "AK820 Pro LCD v{} passed. 16384 pixels, Esc, knob double tap, Fn+W, ten Alt+0229 repeats across reconnect, Fn+Q pairing request and dongle. Peak stack {} bytes on this trace.",
        if v2 { 2 } else { 1 },
        RAM + 32768 - t.min_sp
    );
}

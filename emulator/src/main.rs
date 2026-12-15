//! Offline Cortex-M reset trace. No device I/O.
use std::{collections::VecDeque, env, fs};
use unicorn_engine::{
    RegisterARM as Reg, Unicorn,
    unicorn_const::{Arch, HookType, MemType, Mode, Permission},
};
#[derive(Default)]
struct Trace {
    pwm: [usize; 2],
    scans: Vec<u64>,
    packets: Vec<Vec<u8>>,
    hub: Vec<u8>,
    count: u64,
    accesses: VecDeque<(u64, u64, i64, bool)>,
}
// Matrix index and half-open scan interval. Exercise keys, layer fallthrough, remaps and tap/hold.
const TRACE: &[(u32, usize, usize)] = &[
    (25, 10, 16),
    (24, 20, 26),
    (1, 30, 36),
    (63, 40, 46),
    (40, 50, 62),
    (84, 54, 58),
    (42, 66, 78),
    (84, 70, 74),
    (44, 82, 94),
    (26, 86, 90),
    (41, 98, 102),
    (45, 108, 120),
    (66, 112, 116),
];
fn main() {
    let path = env::args_os().nth(1).expect("path to application .bin");
    let packets = run(&path);
    if let Some(other) = env::args_os().nth(2) {
        let reference = run(&other);
        assert_eq!(packets, reference, "HID traces differ");
        println!("{} identical keyboard reports", packets.len());
    }
}
fn run(path: &std::ffi::OsStr) -> Vec<Vec<u8>> {
    let file = fs::read(path).unwrap();
    let elf = file.starts_with(b"\x7fELF");
    let image = if elf { load_elf(&file) } else { file };
    println!("{} application bytes", image.len());
    samd51j18a::check_image(&image, 0x4000, if elf { 0x3c000 } else { 0x40000 })
        .expect("invalid CTRL application");
    let word = |i: usize| u32::from_le_bytes(image[i..i + 4].try_into().unwrap()) as u64;
    let v12 = image.get(0x6784..0x6790)
        == Some(&[1, 0x4b, 0xd3, 0xe9, 0, 1, 0x70, 0x47, 0xb0, 0x29, 0, 0x20]);
    let mut cpu =
        Unicorn::new_with_data(Arch::ARM, Mode::THUMB | Mode::MCLASS, Trace::default()).unwrap();
    let rw = Permission::READ | Permission::WRITE;
    cpu.mem_map(0, 0x40000, Permission::READ | Permission::EXEC)
        .unwrap();
    cpu.mem_write(0x4000, &image).unwrap();
    cpu.mem_map(0x20000000, 128 * 1024, rw).unwrap();
    cpu.mem_map(0x00800000, 0x10000, Permission::READ).unwrap();
    for (base, len) in [
        (0x40000000, 0x10000),
        (0x41000000, 0x20000),
        (0x42000000, 0x10000),
        (0x43000000, 0x10000),
        (0xe0000000, 0x10000),
    ] {
        cpu.mem_map(base, len, rw).unwrap();
    }
    // Model the external oscillator and both DPLLs as locked.
    for (address, bits) in [
        (0x40001010, 0x101u32),
        (0x40001040, 3),
        (0x40001054, 3),
        (0x41012018, 3),
        (0x41008020, 0x400ff),
    ] {
        cpu.mem_write(address, &bits.to_le_bytes()).unwrap();
    }
    cpu.reg_write(Reg::SP, word(0)).unwrap();
    // v12 timer_read64 loads this software counter. Stand in for the TC ISR only on this build.
    if v12 {
        // send_keyboard copies two words from r4 immediately before submitting the report.
        assert_eq!(
            &image[0x8388..0x8392],
            &[0x09, 0x4a, 0x23, 0x68, 0x13, 0x60, 0x63, 0x68, 0x53, 0x60]
        );
        cpu.add_code_hook(0xc388, 0xc388, |cpu, _, _| {
            let ptr = cpu.reg_read(Reg::R4).unwrap();
            let packet = cpu.mem_read_as_vec(ptr, 8).unwrap();
            println!("v12 keyboard {packet:02x?}");
            cpu.get_data_mut().packets.push(packet);
        })
        .unwrap();
        cpu.add_mem_hook(
            HookType::MEM_READ,
            0x200029b0,
            0x200029b3,
            |cpu, _, _, _, _| {
                let millis = cpu.get_data().count / 1000;
                cpu.mem_write(0x200029b0, &millis.to_le_bytes()).unwrap();
                true
            },
        )
        .unwrap();
    }
    cpu.add_code_hook(1, 0, |cpu, _, _| cpu.get_data_mut().count += 1)
        .unwrap();
    cpu.add_mem_hook(
        HookType::MEM_READ | HookType::MEM_WRITE,
        0x40000000,
        0xffffffff,
        |cpu, kind, address, _, value| {
            if kind == MemType::READ
                && matches!(
                    address,
                    0x42001400
                        | 0x40003800
                        | 0x40003000
                        | 0x40003400
                        | 0x41000000
                        | 0x43001c00
                        | 0x40001c00
                        | 0x4100a000
                        | 0x41012000
                        | 0x43002000
                        | 0x41004000
                        | 0x4100a040
                )
            {
                let mut reg = [0];
                cpu.mem_read(address, &mut reg).unwrap();
                reg[0] &= !1;
                cpu.mem_write(address, &reg).unwrap();
            }
            if kind == MemType::WRITE {
                if address == 0x40003424 && value & 0x2000 != 0 {
                    let word = |addr| {
                        u32::from_le_bytes(
                            cpu.mem_read_as_vec(addr, 4).unwrap().try_into().unwrap(),
                        )
                    };
                    let desc = u64::from(word(0x4100a034));
                    let len = (value >> 16) & 255;
                    assert_eq!(word(desc + 8), 0x40003428);
                    assert_eq!(word(desc) >> 16, len as u32);
                    let payload = cpu
                        .mem_read_as_vec(u64::from(word(desc + 4)) - len as u64, len as usize)
                        .unwrap();
                    let control = word(0x4100a040) & !2;
                    if len == 193 {
                        assert_eq!(payload[0], 0);
                        let chip = match value & 255 {
                            0xa0 => 0,
                            0xbe => 1,
                            _ => panic!("invalid LED address"),
                        };
                        cpu.get_data_mut().pwm[chip] += 1;
                    }
                    // Simulate the last DMA beat and automatic STOP.

                    cpu.mem_write(0x4100a040, &control.to_le_bytes()).unwrap();
                }
                match address {
                    0x40003024 | 0x40003424 => cpu.mem_write(address - 12, &[1]).unwrap(),
                    0x40003004 | 0x40003404 if value & 0x30000 == 0x30000 => {
                        cpu.mem_write(address + 20, &[0]).unwrap()
                    }
                    0x40003028 => cpu.get_data_mut().hub.push(value as u8),
                    _ => {}
                }
            }
            if kind == MemType::READ {
                if address == 0xe0001004 {
                    let ticks = cpu.get_data().count as u32 * 120;
                    cpu.mem_write(address, &ticks.to_le_bytes()).unwrap();
                }
                let v = match address {
                    0x43001c2e => Some(1u16),
                    0x43001c40 => Some(match cpu.mem_read_as_vec(0x43001c04, 1).unwrap()[0] & 31 {
                        12 => 2500,
                        14 => 1200,
                        _ => 0,
                    }),

                    _ => None,
                };
                if let Some(word) = v {
                    cpu.mem_write(address, &word.to_le_bytes()).unwrap();
                }
            }
            if kind == MemType::WRITE
                && matches!(
                    address,
                    0x41008034 | 0x41008038 | 0x41012028 | 0x40003024 | 0x40003424
                )
            {
                println!("serial {address:08x} {value:02x}");
            }
            // Active-low row strobes. QMK also repeats OUTCLR while changing direction.
            if kind == MemType::WRITE
                && matches!(address, 0x41008014 | 0x41008094)
                && value.count_ones() == 1
            {
                let row = match (address, value.trailing_zeros()) {
                    (0x41008094, n @ 4..=9) => Some(n - 4),
                    (0x41008014, n @ 10..=11) => Some(n - 4),
                    (0x41008094, n @ 10..=12) => Some(n - 2),
                    _ => None,
                };
                if let Some(row) = row {
                    let scan = cpu.get_data().scans.len();
                    let mut pins = 255u8;
                    for &(key, from, until) in TRACE {
                        if key / 8 == row && (from..until).contains(&scan) {
                            pins &= !(1 << (key % 8))
                        }
                    }
                    cpu.mem_write(0x41008020, &[pins]).unwrap();
                }
            }
            if kind == MemType::WRITE
                && (0x41000105..0x41000200).contains(&address)
                && address & 15 == 5
                && value & 128 != 0
            {
                let ep = (address - 0x41000105) / 32;
                let word = |addr| {
                    u32::from_le_bytes(cpu.mem_read_as_vec(addr, 4).unwrap().try_into().unwrap())
                        as u64
                };
                let bank = word(0x41000024) + ep * 32 + 16;
                let data = cpu
                    .mem_read_as_vec(word(bank), (word(bank + 4) & 0x3fff) as usize)
                    .unwrap();
                println!("USB IN {ep} {data:02x?}");
                cpu.get_data_mut().packets.push(data);
            }
            let pc = cpu.reg_read(Reg::PC).unwrap();
            let data = cpu.get_data_mut();
            if address == 0x41008094
                && kind == MemType::WRITE
                && value == 16
                && data.scans.last().is_none_or(|&prev| data.count - prev > 8)
            {
                data.scans.push(data.count);
            }
            let item = (pc, address, value, kind == MemType::WRITE);
            if data.accesses.back() != Some(&item) {
                if data.accesses.len() == 12 {
                    data.accesses.pop_front();
                }
                data.accesses.push_back(item);
            }
            true
        },
    )
    .unwrap();
    let result = cpu.emu_start(word(4), 0, 5_000_000, 3_000_000);
    if v12 || elf {
        let hub = usb2422::Config {
            ids: [0x04d8, 0xeec5, 0x0101],
            strings: ["Massdrop Inc.", "Massdrop Hub", "Unavailable"],
            self_powered: true,
            full_speed_only: true,
            bus_power_ma: 40,
            controller_ma: 40,
            include_terminator: true,
        };
        let mut expected = Vec::new();
        for (i, chunk) in hub.registers().chunks_exact(32).enumerate() {
            expected.extend([(i * 32) as u8, 32]);
            expected.extend(chunk);
        }
        assert_eq!(expected, cpu.get_data().hub);
        println!("All 272 hub bytes match v12.");
    }
    println!("PWM pages {:?}", cpu.get_data().pwm);
    if elf {
        assert!(cpu.get_data().pwm.iter().all(|n| *n > 1))
    }
    let mut scans: Vec<_> = cpu
        .get_data()
        .scans
        .windows(2)
        .map(|p| p[1] - p[0])
        .collect();
    assert!(!scans.is_empty(), "no complete scan");
    if !scans.is_empty() {
        scans.sort_unstable();
        println!(
            "{} row-zero intervals, median {} p99 {} ARM instructions",
            scans.len(),
            scans[scans.len() / 2],
            scans[scans.len() * 99 / 100]
        );
    }
    for (pc, addr, value, write) in &cpu.get_data().accesses {
        println!(
            "{pc:08x} {} {addr:08x} {value:08x}",
            if *write { "write" } else { "read " }
        );
    }
    println!(
        "Reset trace {result:?}, {} instructions, PC {:08x}. Peripheral behavior not verified.",
        cpu.get_data().count,
        cpu.reg_read(Reg::PC).unwrap()
    );
    assert!(cpu.get_data().scans.len() > 125, "trace incomplete");
    assert_eq!(cpu.get_data().packets.len(), 36, "incomplete report trace");
    if result.is_err() {
        std::process::exit(1)
    }
    cpu.get_data().packets.clone()
}

/// Collect initialized flash segments only. An ELF file may contain debug and symbol data.
fn load_elf(data: &[u8]) -> Vec<u8> {
    let u32at = |i: usize| u32::from_le_bytes(data[i..i + 4].try_into().unwrap()) as usize;
    let u16at = |i: usize| u16::from_le_bytes(data[i..i + 2].try_into().unwrap()) as usize;
    assert_eq!(&data[4..6], &[1, 1]);
    assert_eq!(u16at(18), 40);
    let mut result = vec![];
    for i in 0..u16at(44) {
        let ph = u32at(28) + i * u16at(42);
        let size = u32at(ph + 16);
        if u32at(ph) != 1 || size == 0 {
            continue;
        }
        let offset = u32at(ph + 4);
        let address = u32at(ph + 12);
        assert!(address >= 0x4000 && address + size <= 0x3c000);
        let dest = address - 0x4000;
        result.resize(result.len().max(dest + size), 255);
        result[dest..dest + size].copy_from_slice(&data[offset..offset + size]);
    }
    result
}

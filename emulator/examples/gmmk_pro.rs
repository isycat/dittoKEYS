//! Offline replay of the linked GMMK Pro examples.
//! Only the registers used by this trace are modeled. No physical USB access.
use ctrl_emulator::cpu::{Cpu, On, Reg, Rights};

const FLASH: u64 = 0x0800_0000;
const RAM: u64 = 0x2000_0000;
const USB: u64 = 0x4000_5c00;
const PMA: u64 = 0x4000_6000;
type Board = Cpu<Trace>;

#[derive(Default, Debug)]
struct Trace {
    rev2: bool,
    wb: Fifos,
    eps: [u16; 8],
    cycles: u32,
    row: u32,
    scans: usize,
    poll: usize,
    step: usize,
    via: bool,
    personal: bool,
    iso: bool,
    config: Vec<u8>,
    ready: bool,
    boot: usize,
    remap: usize,
    reports: Vec<Vec<u8>>,
    min_sp: u64,
    static_end: u64,
    spi: usize,
    done: bool,
}
fn word(cpu: &Board, addr: u64) -> u32 {
    u32::from_le_bytes(cpu.mem_read_as_vec(addr, 4).unwrap().try_into().unwrap())
}
fn half(cpu: &Board, addr: u64) -> u16 {
    word(cpu, addr) as u16
}
fn set(cpu: &mut Board, addr: u64, x: u32) {
    cpu.mem_write(addr, &x.to_le_bytes()).unwrap()
}

fn load(cpu: &mut Board, elf: &[u8]) -> u64 {
    let u32_at = |i: usize| u32::from_le_bytes(elf[i..i + 4].try_into().unwrap()) as usize;
    let u16_at = |i: usize| u16::from_le_bytes(elf[i..i + 2].try_into().unwrap()) as usize;
    assert_eq!(&elf[..6], b"\x7fELF\x01\x01");
    assert_eq!(u16_at(18), 40);
    let (flash, ram) = if cpu.get_data().rev2 {
        (96 * 1024, 28 * 1024)
    } else {
        (256 * 1024, 40 * 1024)
    };
    cpu.mem_map(FLASH, flash, Rights::READ_EXECUTE);
    cpu.mem_map(RAM, ram, Rights::READ_WRITE);
    for i in 0..u16_at(44) {
        let p = u32_at(28) + i * u16_at(42);
        if u32_at(p) != 1 {
            continue;
        }
        let (offset, vma, lma, len, mem) = (
            u32_at(p + 4),
            u32_at(p + 8),
            u32_at(p + 12),
            u32_at(p + 16),
            u32_at(p + 20),
        );
        if vma >= RAM as usize {
            assert!(vma + mem <= RAM as usize + ram - 8);
            cpu.get_data_mut().static_end = cpu.get_data().static_end.max((vma + mem) as u64);
        }
        if len != 0 {
            assert!(lma >= FLASH as usize && lma + len <= FLASH as usize + flash);
            cpu.mem_write(lma as u64, &elf[offset..offset + len])
                .unwrap();
        }
    }
    let stack = u64::from(word(cpu, FLASH));
    assert_eq!(stack, RAM + ram as u64 - 8);
    cpu.set_reg(Reg::Sp, stack);
    cpu.get_data_mut().min_sp = stack;
    let reset = u64::from(word(cpu, FLASH + 4));
    assert_eq!(reset & 1, 1);
    reset
}

// Each 16-bit packet RAM word occupies the low half of a 32-bit bus word.
fn receive(cpu: &mut Board, ep: usize, setup: bool, packet: &[u8]) {
    if cpu.get_data().rev2 {
        if packet.is_empty() {
            return;
        } // EP0 status is generated in hardware
        let wb = &mut cpu.get_data_mut().wb;
        assert!(wb.out[ep].is_empty());
        wb.out[ep].extend(packet);
        wb.ready[ep] = true;
        return;
    }
    let desc = PMA + 16 * ep as u64;
    let rx = PMA + 2 * u64::from(half(cpu, desc + 8));
    let capacity = half(cpu, desc + 12) & !1023;
    assert!(rx >= PMA + 128 && rx + 2 * packet.len() as u64 <= PMA + 1024);
    for (i, pair) in packet.chunks(2).enumerate() {
        cpu.mem_write(rx + 4 * i as u64, pair).unwrap();
    }
    cpu.mem_write(desc + 12, &(capacity | packet.len() as u16).to_le_bytes())
        .unwrap();
    let register = &mut cpu.get_data_mut().eps[ep];
    assert_eq!(*register & 0x3000, 0x3000);
    *register = (*register & !0x3800) | 0xa000 | if setup { 0x800 } else { 0 };
}
fn acknowledge(cpu: &mut Board, ep: usize) -> Vec<u8> {
    if cpu.get_data().rev2 {
        let t = cpu.get_data_mut();
        t.eps[ep] = 1;
        t.wb.complete |= 1 << ep;
        return std::mem::take(&mut t.wb.input[ep]);
    }
    let desc = PMA + 16 * ep as u64;
    let tx = PMA + 2 * u64::from(half(cpu, desc));
    let len = usize::from(half(cpu, desc + 4) & 1023);
    assert!(tx >= PMA + 128 && tx + 2 * len as u64 <= PMA + 1024);
    let reg = &mut cpu.get_data_mut().eps[ep];
    *reg = (*reg & !0x30) | 0xa0;
    (0..len)
        .map(|i| {
            cpu.mem_read_as_vec(tx + (i / 2 * 4 + i % 2) as u64, 1)
                .unwrap()[0]
        })
        .collect()
}
fn host(cpu: &mut Board) -> u32 {
    if !cpu.get_data().rev2 && word(cpu, 0x4800_0000) & (3 << 24) != 2 << 24 {
        return 0;
    }
    let t = cpu.get_data_mut();
    t.poll += 1;
    if t.poll == 1 {
        t.eps.fill(0);
        if t.rev2 {
            t.eps[0] = 1;
            return 4;
        }
        return 0x400; // USB reset
    }
    if t.eps[0] == 0 {
        return 0;
    }
    if t.eps.iter().any(|ep| ep & 0x8080 != 0) {
        return 0x8000;
    }
    let step = t.step;
    let via = t.via;
    let personal = t.personal;
    let release = if t.rev2 { 2 } else { 1 };
    if let Some(ep) = t.eps.iter().position(|v| v & 0x30 == 0x30) {
        let bytes = acknowledge(cpu, ep);
        match (ep, step) {
            (0, 1) => {
                assert_eq!(&bytes[..2], &[18, 1]);
                assert_eq!(&bytes[8..14], &[0x0f, 0x32, 0x44, 0x50, release, 0]);
            }
            (0, 4) => {
                assert!(bytes.is_empty());
            }
            (0, 6) => {
                let t = cpu.get_data_mut();
                t.config.extend_from_slice(&bytes);
                let len = usize::from(u16::from_le_bytes([t.config[2], t.config[3]]));
                if t.config.len() < len {
                    return 0x8000;
                }
                assert_eq!(t.config.len(), len);
                assert_eq!(t.config[4], if via { 3 } else { 2 });
                let mut descriptors = &t.config[9..];
                let mut sizes = Vec::new();
                while !descriptors.is_empty() {
                    let n = usize::from(descriptors[0]);
                    assert!(n >= 2);
                    if descriptors[1] == 5 {
                        assert_eq!(descriptors[3], 3);
                        assert_eq!(descriptors[6], 1);
                        sizes.push((descriptors[2], descriptors[4]));
                    }
                    descriptors = &descriptors[n..];
                }
                let mut expected = vec![(0x81, if personal { 29 } else { 8 }), (0x82, 2)];
                if via {
                    expected.extend([(0x83, 32), (0x01, 32)])
                }
                assert_eq!(sizes, expected);
            }
            (0, 9) | (0, 12) => assert!(bytes.is_empty()),
            (1, 10..) => {
                let t = cpu.get_data_mut();
                let press = |usage: usize| {
                    if personal {
                        let mut report = vec![0; 29];
                        report[1 + usage / 8] = 1 << (usage % 8);
                        report
                    } else {
                        vec![0, 0, usage as u8, 0, 0, 0, 0, 0]
                    }
                };
                let release = || vec![0; if personal { 29 } else { 8 }];
                t.reports.push(bytes);
                if t.reports.len() == 2 {
                    assert_eq!(t.reports, [press(41), release()]);
                    t.ready = !via;
                }
                if t.reports.len() == 4 {
                    assert_eq!(&t.reports[2..], &[press(4), release()]);
                    t.ready = !(personal && t.iso);
                }
                return 0x8000;
            }
            (3, 14) if via => {
                assert_eq!(bytes.len(), 32);
                assert_eq!(&bytes[..3], &[1, 0, 12]);
            }
            (3, 16) if via => {
                assert_eq!(&bytes[..6], &[5, 0, 1, 3, 0, 4]);
                cpu.get_data_mut().remap = 1;
            }
            (3, 18) if via && personal => {
                assert_eq!(&bytes[..6], &[5, 1, 1, 3, 0x7c, 0]);
                cpu.get_data_mut().ready = true;
            }
            _ => panic!("unexpected endpoint {ep} at step {step}: {bytes:?}"),
        }
    } else {
        match step {
            0 => receive(cpu, 0, true, &[0x80, 6, 0, 1, 0, 0, 18, 0]),
            2 => receive(cpu, 0, false, &[]),
            3 => receive(cpu, 0, true, &[0, 5, 7, 0, 0, 0, 0, 0]),
            5 => receive(cpu, 0, true, &[0x80, 6, 0, 2, 0, 0, 255, 0]),
            7 => receive(cpu, 0, false, &[]),
            8 => receive(cpu, 0, true, &[0, 9, 1, 0, 0, 0, 0, 0]),
            10 => receive(cpu, 0, true, &[0x21, 9, 0, 2, 0, 0, 1, 0]),
            11 => receive(cpu, 0, false, &[2]), // Caps Lock on
            13 if via && cpu.get_data().reports.len() == 2 => {
                let mut packet = [0; 32];
                packet[0] = 1;
                receive(cpu, 1, false, &packet);
            }
            15 if via => {
                let mut packet = [0; 32];
                packet[..6].copy_from_slice(&[5, 0, 1, 3, 0, 4]); // Esc to A
                receive(cpu, 1, false, &packet);
            }
            17 if via && personal && cpu.get_data().iso && cpu.get_data().reports.len() == 4 => {
                let mut packet = [0; 32];
                packet[..6].copy_from_slice(&[5, 1, 1, 3, 0x7c, 0]); // Temporarily bind Fn + Esc on ISO
                receive(cpu, 1, false, &packet);
            }
            _ => return 0,
        }
    }
    cpu.get_data_mut().step += 1;
    0x8000
}

#[derive(Default, Debug)]
struct Fifos {
    index: usize,
    out: [std::collections::VecDeque<u8>; 4],
    input: [Vec<u8>; 4],
    ready: [bool; 4],
    complete: u8,
}

fn fifo(cpu: &mut Board, op: ctrl_emulator::cpu::Access) {
    assert_eq!(op.size, 1);
    let offset = op.address - 0x4001_4000;
    let value = op.value as u8;
    let t = cpu.get_data_mut();
    let f = &mut t.wb;
    let ep = f.index;
    if op.write {
        match offset {
            14 => f.index = usize::from(value),
            17 if ep == 0 => {
                if value & 64 != 0 {
                    assert!(f.out[0].is_empty());
                    f.ready[0] = false;
                }
                if value & 2 != 0 || value == 72 {
                    t.eps[0] = 0x30;
                }
            }
            17 if value == 1 => t.eps[ep] = 0x30,
            20 if value & 1 == 0 => f.ready[ep] = false,
            32..=44 => f.input[((offset - 32) / 4) as usize].push(value),
            _ => {}
        }
        return;
    }
    let byte = match offset {
        2 => std::mem::take(&mut f.complete),
        4 => 0,
        6 => {
            if host(cpu) == 4 {
                4
            } else {
                0
            }
        }
        17 if ep == 0 => u8::from(f.ready[0]) | (u8::from(t.eps[0] == 0x30) << 1),
        17 => u8::from(t.eps[ep] == 0x30),
        20 => u8::from(f.ready[ep]),
        22 => f.out[ep].len() as u8,
        23 => 0,
        32..=44 => f.out[((offset - 32) / 4) as usize].pop_front().unwrap(),
        _ => return,
    };
    cpu.mem_write(op.address, &[byte]).unwrap();
}

fn model(cpu: &mut Board) {
    let wb = cpu.get_data().rev2;
    let marker = if wb { 0x2000_6ff8 } else { 0x2000_9ff8 };
    if wb {
        cpu.mem_map(0x4000_0000, 16384, Rights::READ_WRITE);
        cpu.mem_map(0x4001_0000, 4096, Rights::READ_WRITE);
        cpu.mem_map(0x4001_4000, 8192, Rights::READ_WRITE);
    }
    for (addr, len) in [
        (0x4000_5000, 8192),
        (0x4001_3000, 4096),
        (0x4002_1000, 8192),
        (0x4800_0000, 4096),
        (0xe000_1000, 4096),
        (0xe000_e000, 4096),
    ] {
        if !wb || addr >= 0xe000_0000 {
            cpu.mem_map(addr, len, Rights::READ_WRITE);
        }
    }
    cpu.hook_memory(On::Both, 0x4000_0000..=0xefff_ffff, move |cpu, op| {
        let a = op.address;
        if wb && (0x4001_4000..0x4001_4060).contains(&a) {
            fifo(cpu, op);
            return;
        }
        if (USB..USB + 32).contains(&a) {
            let ep = &mut cpu.get_data_mut().eps[((a - USB) / 4) as usize];
            if op.write {
                let value = op.value as u16;
                *ep = ((*ep ^ value) & 0x7070)
                    | (value & 0x070f)
                    | (*ep & value & 0x8080)
                    | if value & 0x8000 != 0 { *ep & 0x800 } else { 0 };
            } else {
                let v = u32::from(*ep);
                set(cpu, a, v);
            }
            return;
        }
        if op.write {
            match a {
                0x4800_0418 | 0x4000_0418 => cpu.get_data_mut().row = (op.value >> 16) & 0x7ff,
                0x4001_300c | 0x4000_3060 => cpu.get_data_mut().spi += 1,
                0xe000_ed0c if op.value & 4 != 0 => {
                    assert!(cpu.get_data().ready);
                    assert_eq!(op.value >> 16, 0x05fa);
                    assert_eq!(word(cpu, marker), 0xdead_beef);
                    assert_eq!(word(cpu, marker + 4), !0xdead_beef);
                    cpu.get_data_mut().done = true;
                }
                _ => {}
            }
            return;
        }
        let value = match a {
            0x4002_1000 => {
                let x = word(cpu, a);
                x | ((x & 0x0101_0000) << 1)
            }
            0x4002_1004 => {
                let x = word(cpu, a);
                x | ((x & 3) << 2)
            }
            0x4001_3008 => 3, // TX empty, received byte ready
            0x4001_0458 => 1,
            0x4001_047c => 3,
            0x4000_3028 => 12,
            0x4800_0010 | 0x4000_0010 => {
                let t = cpu.get_data_mut();
                if t.row == 1 {
                    t.scans += 1;
                    if t.ready {
                        t.boot += 1
                    }
                    if t.remap != 0 {
                        t.remap += 1
                    }
                }
                if t.row == 2 && ((2..12).contains(&t.scans) || (2..12).contains(&t.remap)) {
                    0xfff7
                } else if t.boot > 0 && t.row == 1 << 9 {
                    0xfffb
                }
                // Fn
                else if t.boot > 10 && t.personal && t.iso && t.row == 2 {
                    0xfff7
                } else if t.boot > 10
                    && !(t.personal && t.iso)
                    && t.row == 1 << if t.iso { 2 } else { 10 }
                {
                    if t.iso { 0xfff7 } else { 0xfffb }
                } else {
                    0xffff
                }
            }
            0x4800_0810 | 0x4000_0810 => 0xffff,
            0xe000_1004 => {
                cpu.get_data_mut().cycles += 36000;
                cpu.get_data().cycles
            }
            0x4000_5c44 => host(cpu),
            _ => return,
        };
        set(cpu, a, value);
    });
    cpu.hook_code(None, |cpu| {
        let sp = cpu.reg(Reg::Sp);
        let t = cpu.get_data_mut();
        t.min_sp = t.min_sp.min(sp);
        if t.done {
            cpu.stop();
        }
    })
}
fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("path to the linked GMMK Pro example ELF");
    let via = std::env::args().any(|a| a == "--via");
    let iso = std::env::args().any(|a| a == "--iso");
    let rev2 = std::env::args().any(|a| a == "--rev2");
    let personal = std::env::args().any(|a| a == "--personal");
    let mut cpu = Cpu::new(Trace {
        personal,
        rev2,
        via,
        iso,
        ..Default::default()
    });
    let reset = load(&mut cpu, &std::fs::read(path).unwrap());
    model(&mut cpu);
    let result = cpu.run(reset, u64::MAX, Some(12_000_000));
    let t = cpu.get_data();
    assert!(
        result.is_ok() && t.done,
        "{result:?} PC={:08x} {t:?}",
        cpu.reg(Reg::Pc)
    );
    if personal {
        assert!(t.spi >= 1756);
    } else {
        assert_eq!(
            t.spi,
            2 * (220 * 3 + 218) + 218,
            "Caps Lock must update one LED driver"
        );
    }
    let (revision, marker, rom, flags, cause) = if rev2 {
        (2, 0x2000_6ff8, 0x1fff_e000, 0x4001_0d00, 8)
    } else {
        (1, 0x2000_9ff8, 0x1fff_d800, 0x4002_1024, 1 << 28)
    };
    let (spi, stack) = (t.spi, marker - t.min_sp);
    assert!(
        t.min_sp >= t.static_end + 4096,
        "peak stack {stack} bytes leaves less than 4 KiB headroom on the replay path"
    );
    // Retain only the request words across a software reset. Point a
    // synthetic ROM vector at a sentinel and stop before its first opcode.
    let words = cpu.mem_read_as_vec(marker, 8).unwrap();
    let mut reset_cpu = Cpu::new(Trace {
        rev2,
        ..Default::default()
    });
    let path = std::env::args().nth(1).unwrap();
    load(&mut reset_cpu, &std::fs::read(path).unwrap());
    reset_cpu.mem_write(marker, &words).unwrap();
    reset_cpu.mem_map(flags & !4095, 4096, Rights::READ_WRITE);
    reset_cpu.mem_map(0xe000_e000, 4096, Rights::READ_WRITE);
    reset_cpu.mem_map(rom & !4095, 4096, Rights::READ);
    set(&mut reset_cpu, flags, cause);
    set(&mut reset_cpu, rom, 0x2000_0800);
    set(&mut reset_cpu, rom + 4, (rom + 0x101) as u32);
    reset_cpu.run(reset, rom + 0x100, Some(100_000)).unwrap();
    assert_eq!(reset_cpu.reg(Reg::Pc), rom + 0x100);
    assert_eq!(reset_cpu.reg(Reg::Sp), 0x2000_0800);
    assert_eq!(word(&reset_cpu, marker), 0);
    println!(
        "GMMK Pro rev{revision} ISO={iso} VIA={via}: personal={personal}: USB descriptors, SPI, Esc press/release and Fn bootloader handoff passed. SPI bytes {spi}, peak stack {stack} bytes on this trace."
    );
}

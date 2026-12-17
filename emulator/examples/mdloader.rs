//! Offline Massdrop SRAM applet replay. No serial or HID access.
//! Run from the repo root with mdloader-source and qmk-toolbox-source
//! checkouts in target/ and the owner's keyboard-firmware checkout adjacent.
//! The hooks below trace erase commands and flash stores. They model
//! successful automatic writes, not programming timing, faults or power loss.
use std::fs;
use unicorn_engine::{
    RegisterARM as Reg, Unicorn,
    unicorn_const::{Arch, HookType, Mode, Permission},
};
const NVM: u64 = 0x41004000;
const MAIL: u64 = 0x20018040;
const RET: u64 = 0x2001ffe0;
const BLOCK: usize = 8192;
#[derive(Default)]
struct Nvm {
    erase: Vec<u64>,
    writes: Vec<(u64, usize)>,
}
type Cpu<'a> = Unicorn<'a, Nvm>;
fn word(b: &[u8], at: usize) -> u64 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as u64
}
fn call(c: &mut Cpu, data: &[u8], command: u32, args: [u32; 3]) -> Vec<u32> {
    let mut m = [0u32; 9];
    m[0] = command;
    m[1] = if matches!(command, 0 | 0xf0) { 5 } else { 0 };
    m[2..5].copy_from_slice(&args);
    c.mem_write(
        MAIL,
        &m.into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>(),
    )
    .unwrap();
    c.reg_write(Reg::SP, word(data, 0)).unwrap();
    c.reg_write(Reg::LR, RET | 1).unwrap();
    let r = c.emu_start(word(data, 4), RET, 0, 2_000_000);
    let pc = c.reg_read(Reg::PC).unwrap();
    let reply = c.mem_read_as_vec(MAIL, 36).unwrap();
    let words = (0..9)
        .map(|i| word(&reply, i * 4) as u32)
        .collect::<Vec<_>>();
    r.unwrap();
    assert_eq!(words[0], !command);
    assert_eq!(pc, RET);
    words
}
fn main() {
    let data = fs::read("target/mdloader-source/applet-mdflash.bin").unwrap();
    let md =
        fs::read("target/qmk-toolbox-source/resources/flashutils/win-x64/mdloader.exe").unwrap();
    assert_eq!(data.len(), 1504);
    assert_eq!(word(&data, data.len() - 28), 0x20018000);
    assert_eq!(word(&data, data.len() - 24), MAIL);
    println!(
        "{} bytes matched in mdloader.exe at {:#x}",
        data.len(),
        md.windows(data.len()).position(|w| w == data).unwrap()
    );
    let qmk = fs::read("../keyboard-firmware/isycat/massdrop_ctrl_isycat_v12_emdash.bin").unwrap();
    let mut c =
        Unicorn::new_with_data(Arch::ARM, Mode::THUMB | Mode::MCLASS, Nvm::default()).unwrap();
    for (a, l) in [
        (0, 0x40000),
        (0x20000000, 0x20000),
        (0x40000000, 0x10000),
        (0x41000000, 0x10000),
        (0xe0000000, 0x10000),
        (0x800000, 0x10000),
    ] {
        c.mem_map(a, l, Permission::ALL).unwrap();
    }
    c.mem_map(0x41010000, 0x10000, Permission::ALL).unwrap();
    c.mem_map(0x42000000, 0x10000, Permission::ALL).unwrap();
    c.mem_write(0x20018000, &data).unwrap();
    c.mem_write(0x4000, &qmk).unwrap();
    for (a, v) in [
        (NVM, 0x0534u32),
        (NVM + 8, 0x80060200),
        (NVM + 0x10, 0x0d110001),
        (NVM + 0x18, 0xfffffffc),
        (0x41002018, 0x60060306),
    ] {
        c.mem_write(a, &v.to_le_bytes()).unwrap();
    }
    c.add_mem_hook(HookType::MEM_WRITE, NVM, NVM + 0x3f, |c, _, a, _, v| {
        if a == NVM + 4 && v == 0xa501 {
            let dst = word(&c.mem_read_as_vec(NVM + 0x14, 4).unwrap(), 0);
            c.get_data_mut().erase.push(dst);
            c.mem_write(dst & !8191, &[0xff; BLOCK]).unwrap();
        }
        true
    })
    .unwrap();
    c.add_mem_hook(HookType::MEM_WRITE, 0, 0x3ffff, |c, _, a, l, _| {
        c.get_data_mut().writes.push((a, l));
        true
    })
    .unwrap();
    let init = call(&mut c, &data, 0, [0; 3]);
    assert_eq!(
        init,
        [!0, 0, 0x40000, 0x2001c610, 8192, 0x202000, 512, 512, 32]
    );
    let info = call(&mut c, &data, 0xf0, [0; 3]);
    assert_eq!(&info[..3], &[!0xf0, 0, 1]);
    assert_eq!(qmk.len(), 56108);
    for (i, b) in qmk.chunks(BLOCK).enumerate() {
        let n = b.len() as u32;
        let read = call(&mut c, &data, 3, [init[3], n, 0x4000 + (i * BLOCK) as u32]);
        assert_eq!(&read[..3], &[!3, 0, n]);
        assert_eq!(c.mem_read_as_vec(init[3] as u64, b.len()).unwrap(), b);
    }
    assert!(c.get_data().writes.is_empty() && c.get_data().erase.is_empty());
    println!(
        "INIT {init:x?}, INFO {info:x?}, READ {} exact bytes",
        qmk.len()
    );
    for (a, n) in [
        (0x6000, 8192),
        (0x6000, 512),
        (0x6200, 512),
        (0x6000, 17),
        (0x7e00, 1024),
        (0x3e00, 512),
        (0, 8192),
        (0x4000, 8192),
    ] {
        *c.get_data_mut() = Nvm::default();
        c.mem_write(0, &vec![0x55; 0x40000]).unwrap();
        c.mem_write(init[3].into(), &[0x99; BLOCK]).unwrap();
        c.mem_write(init[3].into(), &vec![0xaa; n as usize])
            .unwrap();
        let r = call(&mut c, &data, 2, [init[3], n, a]);
        let result = c.mem_read_as_vec(0, 0x40000).unwrap();
        let state = c.get_data();
        let mut expected = vec![0x55; 0x40000];
        if a < 0x4000 {
            assert_eq!(&r[1..3], &[2, 0]);
            assert!(state.erase.is_empty() && state.writes.is_empty());
            println!("WRITE {a:#x}+{n}: bootloader rejected, status 2");
        } else {
            // Version 1 accepts a byte count but overwrites the entire
            // containing block, starting at its base even for unaligned offsets.
            let base = a as usize / BLOCK * BLOCK;
            assert_eq!(&r[1..3], &[0, n]);
            assert_eq!(state.erase, [base as u64]);
            assert_eq!(state.writes.len(), BLOCK / 4);
            for (i, &store) in state.writes.iter().enumerate() {
                assert_eq!(store, ((base + 4 * i) as u64, 4));
            }
            expected[base..base + BLOCK].fill(0xff);
            expected[base..base + n as usize].fill(0xaa);
            println!(
                "WRITE {a:#x}+{n}: success, data at {base:#x}, {} erased padding bytes",
                BLOCK - n as usize
            );
        }
        assert!(result == expected);
    }
}

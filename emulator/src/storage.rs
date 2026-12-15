//! RAM-only NVM controller for the linked ARM image. Enable precisely the
//! accessible 16 KiB journal or the 8 KiB virtual SmartEEPROM window.
mod busy;
use crate::{Cpu, HookType, Permission, word};
const CTRL: u64 = 0x41004000;
const SEE: u64 = 0x44000000;

pub(super) fn reclaim() -> bool {
    busy::delay("CTRL_NVM_ERASE_US") != 0
}

#[derive(Default)]
pub(super) struct Nvm {
    start: u64,
    bytes: usize,
    words: Option<usize>,
    commits: usize,
    page: u64,
    busy: busy::Busy,
    ack: Option<u64>,
}
impl Nvm {
    pub(super) fn acknowledge(&mut self, host_us: u64) {
        self.busy.check_readback();
        self.ack = Some(host_us);
    }
    pub(super) fn down(&self, us: u64, t: &crate::transfer::Transfer) -> bool {
        self.busy.down(us, t)
    }
    pub(super) fn extra_us(&self) -> u64 {
        if self.busy.delays.budget == 0 {
            0
        } else {
            self.busy.delays.budget + 45_000
        }
    }
}
pub(super) fn configure(cpu: &mut Cpu, layout: &str, initial: &[u8]) {
    let (start, bytes, stat) = match layout {
        "flash" => (0x3c000, 0x4000, 0u32),
        "shared" => (0x38000, 0x4000, 0x30100),
        "see" => (SEE, 0x2000, 0x40200),
        _ => panic!("CTRL_STORAGE must be flash, shared or see"),
    };
    let rw = Permission::READ | Permission::WRITE;
    if stat != 0 {
        // Reserved SEE backing blocks cannot be used as ordinary flash.
        let base = if start == SEE { 0x38000 } else { 0x3c000 };
        cpu.mem_unmap(base, (0x40000 - base) as usize).unwrap();
    }
    if start == SEE {
        cpu.mem_map(start, bytes, rw).unwrap();
    } else {
        cpu.mem_protect(start, bytes, rw).unwrap();
    }
    cpu.get_data_mut().nvm = Nvm {
        start,
        bytes,
        ..Default::default()
    };
    if initial.is_empty() {
        cpu.mem_write(start, &vec![0xff; bytes]).unwrap();
        if start == SEE {
            cpu.mem_write(start, &[0x5a; 1024]).unwrap();
        }
    } else {
        assert_eq!(initial.len(), bytes);
        cpu.mem_write(start, initial).unwrap();
    }
    for (offset, bits) in [(8, 0x80060200u32), (0x18, 0xffffffff), (0x2c, stat)] {
        cpu.mem_write(CTRL + offset, &bits.to_le_bytes()).unwrap();
    }
    cpu.mem_write(CTRL + 0x12, &[0x11, 0]).unwrap(); // READY, AFIRST
    if initial.is_empty() {
        busy::configure(cpu, start, bytes, stat);
    }
    cpu.add_mem_hook(
        HookType::MEM_WRITE,
        start,
        start + bytes as u64 - 1,
        move |cpu, _, address, size, _| {
            assert_eq!(size, 4);
            assert_eq!(address % 4, 0);
            if start == SEE {
                assert!(
                    (SEE + 1024..SEE + 5120).contains(&address),
                    "write outside settings slots"
                );
                let us = cpu.get_data().elapsed_us();
                let busy = &mut cpu.get_data_mut().nvm.busy;
                busy.flushing = false;
                busy.start(us, busy.delays.word);
                cpu.mem_write(CTRL + 0x2c, &(stat | 2).to_le_bytes())
                    .unwrap();
            } else {
                // The test requires a full sequential page in manual mode.
                assert_eq!(word(cpu, address), u32::MAX, "page is not erased");
                let n = &mut cpu.get_data_mut().nvm;
                let words = n.words.as_mut().expect("missing page buffer clear");
                if *words == 0 {
                    n.page = address & !511;
                }
                assert!(*words < 128);
                assert_eq!(n.page + *words as u64 * 4, address);
                *words += 1;
                cpu.mem_write(CTRL + 0x14, &(address as u32).to_le_bytes())
                    .unwrap();
            }
            true
        },
    )
    .unwrap();
    cpu.add_mem_hook(
        HookType::MEM_WRITE,
        CTRL + 4,
        CTRL + 5,
        move |cpu, _, _, size, v| {
            assert_eq!(size, 2);
            let us = cpu.get_data().elapsed_us();
            if start == SEE {
                assert_eq!(v, 0xa533, "expected SEE flush");
                cpu.mem_write(CTRL + 0x2c, &stat.to_le_bytes()).unwrap();
                let n = &mut cpu.get_data_mut().nvm;
                n.commits += 1;
                n.busy.flushing = true;
                n.busy.start(us, n.busy.delays.flush);
                return true;
            }
            assert_eq!(
                word(cpu, CTRL) & 0xc030,
                0xc000,
                "manual mode with both caches disabled"
            );
            match v {
                0xa515 => {
                    let n = &mut cpu.get_data_mut().nvm;
                    n.busy.start(us, 0);
                    assert_eq!(n.words.replace(0), None);
                }
                0xa503 => {
                    let n = &mut cpu.get_data_mut().nvm;
                    assert_eq!(n.words.take(), Some(128));
                    n.busy.start(us, n.busy.delays.page);
                    n.commits += 1;
                }
                0xa501 => {
                    let block = u64::from(word(cpu, CTRL + 0x14));
                    assert!(block == start || block == start + 8192);
                    cpu.get_data_mut().nvm.busy.erase(us);
                    cpu.mem_write(block, &[0xff; 8192]).unwrap();
                }
                _ => panic!("unexpected NVM command {v:x}"),
            }
            true
        },
    )
    .unwrap();
}
pub(super) fn snapshot(cpu: &Cpu, first: bool) -> Vec<u8> {
    let n = &cpu.get_data().nvm;
    assert!(n.words.is_none());
    n.busy.verify(cpu.get_data());
    if first {
        assert!(n.commits > 0, "no persisted settings");
        if n.start != SEE {
            assert_eq!(n.commits % 4, 0, "partial flash snapshot");
        }
    } else {
        assert_eq!(n.commits, 0, "unexpected save during reboot");
    }
    let bytes = cpu.mem_read_as_vec(n.start, n.bytes).unwrap();
    if n.busy.delays.erase != 0 {
        assert_eq!(
            bytes[8192..],
            busy::full_log()[8192..],
            "newest block overwritten during reclaim"
        );
    }
    if n.start == SEE {
        assert_eq!(&bytes[..1024], &[0x5a; 1024]);
    }
    println!(
        "NVM {:08x}, {} commits (pages or flushes)",
        n.start, n.commits
    );
    bytes
}

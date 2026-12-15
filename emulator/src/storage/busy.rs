//! Artificial controller latencies in the ARM settings replay. These are
//! scenario inputs, not measured flash timings. The ARM image itself polls
//! NVMCTRL and consumes the simulated time. No host sleeps or skipped scans.
use super::{CTRL, SEE};
use crate::{Cpu, HookType, Machine};

pub(super) fn delay(name: &str) -> u64 {
    std::env::var(name)
        .map(|s| u64::from(s.parse::<u32>().expect("NVM delay in whole microseconds")))
        .unwrap_or(0)
}

#[derive(Default)]
pub(super) struct Delays {
    pub page: u64,
    pub erase: u64,
    pub word: u64,
    pub flush: u64,
    pub budget: u64,
}
impl Delays {
    pub fn from_env(see: bool) -> Self {
        let mut d = Self {
            page: delay("CTRL_NVM_PAGE_US"),
            erase: delay("CTRL_NVM_ERASE_US"),
            word: delay("CTRL_NVM_WORD_US"),
            flush: delay("CTRL_NVM_FLUSH_US"),
            budget: 0,
        };
        if see {
            assert!(
                d.page == 0 && d.erase == 0,
                "page and erase delays require flash or shared"
            );
        } else {
            assert!(
                d.word == 0 && d.flush == 0,
                "word and flush delays require see"
            );
        }
        // A maximum of 512 changed SEE words or four flash pages per save.
        d.budget = 4 * d.page + d.erase + 512 * d.word + d.flush;
        if d.budget > 0 {
            assert!(
                std::env::var_os("CTRL_STORAGE").is_some(),
                "set CTRL_STORAGE for NVM delays"
            );
            assert!(
                std::env::var_os("CTRL_VIA_MACRO").is_none(),
                "run the keymap replay for NVM delays"
            );
        }
        d
    }
}
#[derive(Default)]
pub(super) struct Busy {
    pub delays: Delays,
    until: Option<u64>,
    press: Option<u64>,
    polls: u64,
    spans: usize,
    total: u64,
    erases: usize,
    pub flushing: bool,
    readback: [u64; 8],
}
impl Busy {
    pub fn check_readback(&self) {
        if self.delays.budget != 0 {
            assert!(
                self.readback.iter().all(|&bits| bits == u64::MAX),
                "incomplete journal readback"
            );
        }
    }
    pub fn start(&mut self, us: u64, delay: u64) {
        assert!(self.until.is_none(), "command or write before NVM ready");
        if delay == 0 {
            return;
        }
        self.press.get_or_insert(us + 1);
        self.until = Some(us + delay);
        self.spans += 1;
        self.total += delay;
    }
    pub fn erase(&mut self, us: u64) {
        self.erases += 1;
        self.start(us, self.delays.erase);
    }
    pub fn down(&self, us: u64, t: &crate::transfer::Transfer) -> bool {
        let ms = t.press_ms;
        if self.delays.budget == 0 {
            return (ms..ms + 20).contains(&(us / 1000));
        }
        let fresh = t.end_us + self.delays.budget;
        (fresh..fresh + 20_000).contains(&us)
            || self
                .press
                .is_some_and(|start| (start..start + self.delays.budget + 25_000).contains(&us))
    }
    pub fn verify(&self, m: &Machine) {
        if self.delays.budget == 0 {
            return;
        }
        self.check_readback();
        let start = self.press.expect("no NVM delay exercised");
        assert!(self.until.is_none(), "controller still busy");
        assert_eq!(self.erases, usize::from(self.delays.erase != 0));
        let end = start + self.delays.budget + 25_000;
        let [
            (down, first),
            (up, released),
            (again, second),
            (last, clear),
        ] = m.reports[..]
        else {
            panic!("missed or extra reports during NVM stall: {:?}", m.reports);
        };
        let fresh = m.usb.transfer.as_ref().unwrap().end_us + self.delays.budget;
        assert!((start..end).contains(&down) && (end..fresh).contains(&up));
        assert!((fresh..fresh + 20_000).contains(&again) && last >= fresh + 20_000);
        let b = [0, 0, 5, 0, 0, 0, 0, 0];
        if std::env::var_os("CTRL_VIA_SAVE").is_none() {
            let ack = m.nvm.ack.expect("native commit not acknowledged");
            assert!(
                start < ack && ack < fresh,
                "D5 ack {ack} must fall between the two key presses"
            );
            let previous = if self.delays.erase != 0 || std::env::var_os("CTRL_DEFAULTS").is_some()
            {
                6
            } else {
                4
            };
            assert!(
                first == b || first == [0, 0, previous, 0, 0, 0, 0, 0],
                "unexpected binding during commit: {first:?}"
            );
            println!(
                "Overlapping press {start} µs, usage {} at {down} µs, D5 host acknowledgment {ack} µs",
                first[2]
            );
        } else {
            assert_eq!(first, b);
        }
        assert_eq!(second, b, "fresh press must use committed binding");
        assert_eq!([released, clear], [[0; 8]; 2]);
        assert!(m.consumer.is_empty());
        let gap = m
            .scans
            .windows(2)
            .map(|s| (s[1] - s[0]) / m.rate)
            .max()
            .unwrap();
        println!(
            "NVM {} busy intervals, {} µs injected, {} busy polls. Longest scan {gap} µs, held key host press/release {}/{} µs",
            self.spans,
            self.total,
            self.polls,
            m.arrived(down) - start,
            m.arrived(up) - end
        );
    }
}
pub(super) fn configure(cpu: &mut Cpu, start: u64, bytes: usize, stat: u32) {
    let see = start == SEE;
    let delays = Delays::from_env(see);
    if delays.budget == 0 {
        return;
    }
    if delays.erase != 0 {
        assert!(
            std::env::var_os("CTRL_DEFAULTS").is_none(),
            "erase scenario starts with saved defaults"
        );
        cpu.mem_write(start, &full_log()).unwrap();
    }
    cpu.get_data_mut().nvm.busy.delays = delays;
    // The device polls STATUS.READY for page writes and block erases, and
    // SEESTAT.BUSY for SmartEEPROM. Preserve AFIRST, SBLK, PSZ and LOAD.
    let register = CTRL + if see { 0x2c } else { 0x12 };
    cpu.add_mem_hook(
        HookType::MEM_READ,
        register,
        register,
        move |cpu, _, _, _, _| {
            let m = cpu.get_data_mut();
            let now = m.elapsed_us();
            let busy = &mut m.nvm.busy;
            let Some(until) = busy.until else {
                return true;
            };
            let waiting = now < until;
            if waiting {
                busy.polls += 1;
            } else {
                busy.until = None;
            }
            if see {
                let value = stat | if busy.flushing { 0 } else { 2 } | if waiting { 4 } else { 0 };
                cpu.mem_write(register, &value.to_le_bytes()).unwrap();
            } else {
                cpu.mem_write(register, &[if waiting { 0x10 } else { 0x11 }, 0])
                    .unwrap();
            }
            true
        },
    )
    .unwrap();
    cpu.add_mem_hook(
        HookType::MEM_READ,
        start,
        start + bytes as u64 - 1,
        move |cpu, _, address, size, _| {
            let n = &mut cpu.get_data_mut().nvm;
            assert!(n.busy.until.is_none(), "journal read while NVM busy");
            // All fixtures target slot zero. Require a full CPU read after
            // the fourth page write or the buffered SmartEEPROM flush.
            if n.commits == if see { 1 } else { 4 } {
                let base = start + if see { 1024 } else { 0 };
                if (base..base + 2048).contains(&address) {
                    assert_eq!(size, 4);
                    let word = (address - base) as usize / 4;
                    n.busy.readback[word / 64] |= 1u64 << (word % 64);
                }
            }
            true
        },
    )
    .unwrap();
}

// Fill both erase blocks with valid successive snapshots. The last slot
// is newest, so the first block must be reclaimed to commit the changed map.
pub(super) fn full_log() -> Vec<u8> {
    let mut image = vec![0xff; 16384];
    let mut config = isycat::Config::default();
    // Distinguish the prior valid record from both the new B mapping and
    // a silent fallback to the firmware default A.
    config.map.keys[0][25] = isycat::binding(6);
    let snapshot = config.encode().unwrap();
    assert!(isycat::persistence::save(&snapshot, |record| {
        for (i, slot) in image.as_chunks_mut::<2048>().0.iter_mut().enumerate() {
            slot[..4].copy_from_slice(b"DKS1");
            slot[4..8].copy_from_slice(&(i as u32).to_le_bytes());
            slot[8..12].copy_from_slice(&(record.len() as u32).to_le_bytes());
            slot[12..12 + record.len()].copy_from_slice(record);
            let mut crc = !0u32;
            for &b in &slot[4..2044] {
                crc ^= u32::from(b);
                for _ in 0..8 {
                    crc = if crc & 1 == 1 {
                        (crc >> 1) ^ 0xedb88320
                    } else {
                        crc >> 1
                    };
                }
            }
            slot[2044..].copy_from_slice(&(!crc).to_le_bytes());
        }
        true
    }));
    image
}

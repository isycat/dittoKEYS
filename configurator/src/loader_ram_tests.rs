//! In-memory SAM-BA monitor for the host RAM transport. No serial port.
//! The peer implements the mailbox ABI independently of the host code.
use super::{Ram, Wire};
use firmware_image::update::{Error, device::Link};
use std::task::{Context, Poll, Waker};

const RAM: usize = 0x2001_8000;
const MAILBOX: usize = 0x2001_8040;
const DATA: usize = 0x2001_9000;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Fault {
    None,
    BadHelper,
    Busy,
    BadCompletion,
    Status,
    Short,
    BadChecksum,
    BadData,
    Disconnect,
    // Drop the connection after changing flash but before acknowledging it.
    AfterErase(usize),
    AfterPage(usize),
}

struct Monitor {
    ram: Vec<u8>,
    pending: Option<(usize, usize)>,
    time: u64,
    fault: Fault,
    injected: bool,
    transfers: Vec<(usize, usize)>,
    board: Option<Board>,
    commands: usize,
    replies: usize,
    sleeps: u64,
}

struct Board {
    flash: Vec<u8>,
    control: u16,
    programs: Vec<(usize, usize)>,
    erases: usize,
}

fn flash_byte(address: usize) -> u8 {
    let n = address as u32;
    (n.wrapping_mul(0x9e37_79b9) >> 24) as u8
}

impl Monitor {
    fn new(fault: Fault) -> Self {
        Self {
            ram: vec![0; DATA + 8192 - RAM],
            pending: None,
            time: 0,
            fault,
            injected: false,
            transfers: Vec::new(),
            board: None,
            commands: 0,
            replies: 0,
            sleeps: 0,
        }
    }

    fn bytes(&mut self, address: usize, n: usize) -> &mut [u8] {
        assert!(address >= RAM, "unexpected direct access at {address:#x}");
        let i = address - RAM;
        &mut self.ram[i..i + n]
    }

    fn get(&mut self, index: usize) -> u32 {
        u32::from_le_bytes(self.bytes(MAILBOX + index * 4, 4).try_into().unwrap())
    }

    fn put(&mut self, index: usize, value: u32) {
        self.bytes(MAILBOX + index * 4, 4)
            .copy_from_slice(&value.to_le_bytes());
    }

    fn run(&mut self) -> Result<(), Error> {
        assert!(self.ram[..64].iter().any(|&b| b != 0));
        let cmd = self.get(0);
        let n = self.get(3);
        let addr = self.get(4);
        assert_eq!(self.get(2), DATA as u32);
        assert_eq!(self.get(5), !addr);
        assert_eq!(self.get(6), !n);
        assert_eq!(self.get(7), !cmd);
        assert!((4..=8192).contains(&n));
        assert_eq!((addr | n) & 3, 0);
        assert!(addr <= 0x40000 - n);
        self.transfers.push((addr as usize, n as usize));
        let expected = self.get(8);
        let payload = &mut self.ram[DATA - RAM..DATA - RAM + n as usize];
        if let Some(board) = &mut self.board {
            let address = addr as usize;
            let end = address + n as usize;
            assert!(end <= 0x3c000);
            let dest = &mut board.flash[address..end];
            if cmd != 3 {
                assert!(address >= 0x4000 && end <= 0x38000);
                assert_eq!(board.control, 0xc004);
                assert_eq!(address / 8192, (end - 1) / 8192);
            }
            match cmd {
                3 => payload.copy_from_slice(dest),
                0x13 => {
                    assert_eq!(n, 8192);
                    dest.fill(0xff);
                    board.erases += 1;
                    if self.fault == Fault::AfterErase(address) {
                        self.injected = true;
                        return Err(Error::Transport);
                    }
                }
                2 | 0x20 => {
                    assert!(dest.iter().all(|b| *b == 0xff));
                    assert_eq!((addr | n) % 512, 0);
                    if cmd == 0x20 {
                        assert_ne!(addr, 0x4000);
                        let mut crc = !0u32;
                        for &byte in payload.iter() {
                            crc ^= u32::from(byte);
                            for _ in 0..8 {
                                crc = if crc & 1 != 0 {
                                    (crc >> 1) ^ 0xedb88320
                                } else {
                                    crc >> 1
                                };
                            }
                        }
                        assert_eq!(!crc, expected);
                    } else {
                        assert_eq!(n, 512);
                    }
                    board.programs.push((address, n as usize));
                    for (i, page) in payload.chunks_exact(512).enumerate() {
                        let offset = i * 512;
                        dest[offset..offset + 512].copy_from_slice(page);
                        if self.fault == Fault::AfterPage(address + offset) {
                            self.injected = true;
                            return Err(Error::Transport);
                        }
                    }
                }
                _ => panic!("unsupported helper command"),
            }
        } else {
            assert_eq!(cmd, 3, "export attempted a non-read command");
            for (i, b) in payload.iter_mut().enumerate() {
                *b = flash_byte(addr as usize + i);
            }
        }
        let mut sum = payload
            .as_chunks::<4>()
            .0
            .iter()
            .fold(0u32, |s, b| s.rotate_left(5) ^ u32::from_le_bytes(*b));
        if cmd == 2 {
            assert_eq!(sum, expected);
        }
        self.injected |= !matches!(
            self.fault,
            Fault::None | Fault::AfterPage(_) | Fault::AfterErase(_)
        );
        match self.fault {
            Fault::Busy => return Ok(()),
            Fault::Disconnect => return Err(Error::Transport),
            Fault::BadChecksum => sum ^= 1,
            Fault::BadData => self.bytes(DATA, 4)[0] ^= 0x40,
            Fault::BadHelper => panic!("corrupt helper was executed"),
            _ => {}
        }
        self.put(8, sum);
        self.put(2, if self.fault == Fault::Short { n - 4 } else { n });
        self.put(1, if self.fault == Fault::Status { 3 } else { 0 });
        self.put(
            0,
            if self.fault == Fault::BadCompletion {
                !2
            } else {
                !cmd
            },
        );
        Ok(())
    }
}

fn hex(s: &str) -> usize {
    assert_eq!(s.len(), 8);
    usize::from_str_radix(s, 16).unwrap()
}

impl Link for Monitor {
    fn now_ms(&self) -> u64 {
        self.time
    }

    async fn version(&mut self) -> Result<Vec<u8>, Error> {
        assert!(self.board.is_some());
        self.commands += 1;
        self.replies += 1;
        Ok(b"v2.20 Mar 27 2019 10:04:47 [ctrl]\n\r".to_vec())
    }

    async fn exchange(&mut self, command: &str, reply: &mut [u8]) -> Result<(), Error> {
        self.time += 1;
        self.commands += 1;
        self.replies += usize::from(!reply.is_empty());
        assert!(self.time < 120_000, "unbounded monitor polling");
        assert!(self.pending.is_none(), "missing binary payload");
        if let Some(board) = &mut self.board {
            let value: u32 = match command {
                "N#" => 0x0d0a,
                "w41002018,#" => 0x60060306,
                "w41004008,#" => 0x80060200,
                "h41004012,#" => 0x0f11,
                "w4100402c,#" => 0x30111,
                "w41004018,#" => u32::MAX,
                "w40000810,#" => 0x00f8bfff,
                "w4100600c,#" | "h4100400e,#" | "h41004010,#" => 0,
                "h41004000,#" => board.control as u32,
                "w008061fc,#" | "w00806010,#" | "w00806014,#" | "w00806018,#" => 1,
                "H41004000,c004#" => {
                    board.control = 0xc004;
                    return Ok(());
                }
                "H41004000,0004#" => {
                    board.control = 4;
                    return Ok(());
                }
                _ => 0,
            };
            if value != 0 || command.starts_with("h41") || command == "w4100600c,#" {
                reply.copy_from_slice(&value.to_le_bytes()[..reply.len()]);
                return Ok(());
            }
        }
        if command == "G20018000#" {
            assert!(reply.is_empty());
            return self.run();
        }
        let (op, body) = command.split_at(1);
        let (address, arg) = body.strip_suffix('#').unwrap().split_once(',').unwrap();
        let addr = hex(address);
        match op {
            "S" => {
                assert!(reply.is_empty());
                self.pending = Some((addr, hex(arg)));
            }
            "W" => {
                assert!(reply.is_empty());
                self.bytes(addr, 4)
                    .copy_from_slice(&(hex(arg) as u32).to_le_bytes());
            }
            "R" | "w" => {
                let n = if op == "R" {
                    hex(arg)
                } else {
                    assert!(arg.is_empty());
                    4
                };
                assert_eq!(n, reply.len());
                reply.copy_from_slice(self.bytes(addr, n));
            }
            _ => panic!("unsupported command {command}"),
        }
        Ok(())
    }
}

impl Wire for Monitor {
    async fn send(&mut self, data: &[u8]) -> Result<(), Error> {
        let (addr, n) = self.pending.take().unwrap();
        assert!(data.len() <= n && !data.is_empty());
        self.bytes(addr, data.len()).copy_from_slice(data);
        if self.fault == Fault::BadHelper && addr == RAM {
            self.injected = true;
            self.bytes(RAM, 1)[0] ^= 1;
        }
        if data.len() < n {
            self.pending = Some((addr + data.len(), n - data.len()));
        }
        Ok(())
    }

    async fn pause(&mut self, ms: u32) -> Result<(), Error> {
        self.sleeps += u64::from(ms);
        self.time += u64::from(ms);
        Ok(())
    }
}

fn complete<T>(future: impl Future<Output = T>) -> T {
    let mut future = std::pin::pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("memory monitor never yields"),
    }
}

fn synthetic_update() -> (Vec<u8>, Vec<u8>) {
    let mut image = vec![0x5a; 132644];
    for (i, v) in image[..608].as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let value: u32 = match i {
            0 => 0x2001_fff8,
            7..=10 | 13 => 0,
            _ => 0x4000 + 609,
        };
        v.copy_from_slice(&value.to_le_bytes());
    }
    let tags = b"Massdrop\0CTRL Keyboard\0v2.18Jun 22 2018 17:28:08";
    image[700..700 + tags.len()].copy_from_slice(tags);
    let mut installed = vec![0xff; 0x34000];
    installed[..128132].copy_from_slice(&image[..128132]);
    image[1024..].fill(0x33);
    (installed, image)
}

#[test]
fn windowed_transfers_keep_the_vector_page_separate() {
    assert_eq!(super::crc32(b"123456789"), 0xcbf43926);
    let (installed, image) = synthetic_update();
    replay_update(&installed, &image);
}

#[test]
#[ignore = "requires DITTOKEYS_CTRL_DUMP and DITTOKEYS_BUNDLE"]
fn captured_update_wire_budget() {
    let dump = std::fs::read(std::env::var_os("DITTOKEYS_CTRL_DUMP").unwrap()).unwrap();
    let root = std::path::PathBuf::from(std::env::var_os("DITTOKEYS_BUNDLE").unwrap());
    let firmware = std::fs::read(root.join("both/isycat.bin")).unwrap();
    replay_update(&dump, &firmware);
    interrupted_update(&dump, &firmware);
}

fn boot(flash: Vec<u8>, fault: Fault) -> Monitor {
    let mut wire = Monitor::new(fault);
    wire.board = Some(Board {
        flash,
        control: 4,
        programs: vec![],
        erases: 0,
    });
    wire
}

fn original_flash(dump: &[u8]) -> Vec<u8> {
    let mut flash = vec![0xa5; 0x40000];
    flash[0x4000..0x38000].copy_from_slice(dump);
    flash
}

#[test]
fn cold_restore_after_lost_batch_replies() {
    let (installed, image) = synthetic_update();
    interrupted_update(&installed, &image);
}

fn interrupted_update(dump: &[u8], firmware: &[u8]) {
    use firmware_image::update::device;
    let original = original_flash(dump);
    let last = 0x4000 + (firmware.len() - 1) / 512 * 512;
    let mut review = boot(original.clone(), Fault::None);
    let mut reader = Ram::new(&mut review);
    let id = complete(device::identify(&mut reader)).unwrap();
    let record = complete(device::prepare_auto(&mut reader, id, firmware))
        .unwrap()
        .record()
        .to_vec();
    assert!(review.board.unwrap().flash == original);
    for fault in [
        Fault::AfterErase(0x4000),
        Fault::AfterErase(last & !8191),
        Fault::AfterPage(0x4200),
        Fault::AfterPage(0x5e00),
        Fault::AfterPage(0x7000),
        Fault::AfterPage(last),
        Fault::AfterPage(0x4000),
    ] {
        let mut wire = boot(original.clone(), fault);
        let mut writer = Ram::confirmed(&mut wire);
        let id = complete(device::identify(&mut writer)).unwrap();
        let plan = complete(device::prepare_auto(&mut writer, id, firmware)).unwrap();
        assert_eq!(
            complete(plan.install(&mut writer, &record, |_| {})),
            Err(Error::Transport)
        );
        assert!(wire.injected, "{fault:?}");
        let interrupted = wire.board.unwrap().flash;
        assert!(interrupted[..0x4000] == original[..0x4000]);
        assert!(interrupted[0x38000..] == original[0x38000..]);
        if fault != Fault::AfterPage(0x4000) {
            assert!(interrupted[0x4000..0x4200].iter().all(|b| *b == 0xff));
        }
        // Lose the helper, all RAM, and the host plan. Interrupt the first
        // restore too, then retry with just the persisted recovery record.
        let mut cold = boot(interrupted, Fault::AfterPage(0x4400));
        let mut restore = Ram::confirmed(&mut cold);
        let id = complete(device::identify(&mut restore)).unwrap();
        assert_eq!(
            complete(device::recover(&mut restore, id, &record, |_| {})),
            Err(Error::Transport)
        );
        assert!(cold.injected);
        let mut retry = boot(cold.board.unwrap().flash, Fault::None);
        let mut reader = Ram::new(&mut retry);
        let id = complete(device::identify(&mut reader)).unwrap();
        let reviewed = complete(device::prepare_recovery(&mut reader, id, &record)).unwrap();
        assert_eq!(retry.board.as_ref().unwrap().erases, 0);
        let mut restore = Ram::confirmed(&mut retry);
        let current = complete(device::identify(&mut restore)).unwrap();
        let plan = complete(device::prepare_recovery(&mut restore, current, &record)).unwrap();
        assert!(plan.matches_review(id, &record, reviewed.snapshot_digest()));
        complete(plan.install(&mut restore, &record, |_| {})).unwrap();
        let board = retry.board.unwrap();
        assert!(board.flash == original, "{fault:?}");
        assert_eq!(board.control, 4);
        assert_eq!(board.programs.last(), Some(&(0x4000, 512)));
    }
}

fn replay_update(dump: &[u8], firmware: &[u8]) {
    use firmware_image::update::device;
    let flash = original_flash(dump);
    let mut expected = flash.clone();
    expected[0x4000..0x4000 + firmware.len().next_multiple_of(8192)].fill(0xff);
    expected[0x4000..0x4000 + firmware.len()].copy_from_slice(firmware);
    let mut wire = boot(flash, Fault::None);
    let mut review = Ram::new(&mut wire);
    let id = complete(device::identify(&mut review)).unwrap();
    let record = complete(device::prepare_auto(&mut review, id, firmware))
        .unwrap()
        .record()
        .to_vec();
    assert_eq!(wire.board.as_ref().unwrap().erases, 0);
    println!(
        "Review: {} commands, {} replies",
        wire.commands, wire.replies
    );
    let mut confirmed = Ram::confirmed(&mut wire);
    assert_eq!(complete(device::identify(&mut confirmed)).unwrap(), id);
    let plan = complete(device::prepare_auto(&mut confirmed, id, firmware)).unwrap();
    complete(plan.install(&mut confirmed, &record, |_| {})).unwrap();
    let board = wire.board.unwrap();
    assert!(board.flash == expected);
    assert_eq!(board.control, 4);
    assert_eq!(board.erases, firmware.len().div_ceil(8192));
    assert_eq!(board.programs.last(), Some(&(0x4000, 512)));
    assert_eq!(board.programs.len(), board.erases + 1);
    if firmware.len() <= 17 * 8192 {
        assert!(wire.commands <= if cfg!(windows) { 5400 } else { 9600 });
        assert!(wire.sleeps < 400);
    }
    println!(
        "Review + install: {} bytes, {} commands, {} replies, {} requested sleep ms, {} RAM calls, {} program calls",
        firmware.len(),
        wire.commands,
        wire.replies,
        wire.sleeps,
        wire.transfers.len(),
        board.programs.len()
    );
}

#[test]
fn ram_reads_match_flash_across_helper_buffer_boundaries() {
    let mut wire = Monitor::new(Fault::None);
    let mut link = Ram::new(&mut wire);
    for (start, n) in [(0, 8), (0x4000, 8192 * 2 + 12), (0x3bffc, 4)] {
        let mut out = vec![0; n];
        complete(link.read_flash(start, &mut out)).unwrap();
        assert_eq!(out, (start..start + n).map(flash_byte).collect::<Vec<_>>());
    }
    assert!(wire.pending.is_none());
    assert!(wire.transfers.len() >= 5);
}

#[test]
fn ram_rejects_bad_ranges_before_uploading_any_code() {
    let mut wire = Monitor::new(Fault::None);
    let mut reader = Ram::new(&mut wire);
    assert_eq!(
        complete(reader.run(0x20, 0x6000, 8192, 0)),
        Err(Error::Protected)
    );
    for (cmd, size) in [(2, 512), (0x13, 8192)] {
        assert_eq!(
            complete(reader.run(cmd, 0x4000, size, 0)),
            Err(Error::Protected)
        );
    }
    let mut writer = Ram::confirmed(&mut wire);
    for (cmd, start, size) in [
        (2, 0x3e00, 512),
        (2, 0x4004, 512),
        (2, 0x38000, 512),
        (2, 0x4200, 512),
        (0x20, 0x4000, 8192),
        (0x20, 0x4200, 8192),
        (0x20, 0x6000, 516),
        (0x20, 0x38000, 512),
        (0x13, 0x2000, 8192),
        (0x13, 0x38000, 8192),
        (0x13, 0x4000, 512),
        (0x99, 0x4000, 512),
    ] {
        assert_eq!(
            complete(writer.run(cmd, start, size, 0)),
            Err(Error::Protected)
        );
    }
    for (start, size) in [(0, 0), (0, 8196), (0x3fffc, 8), (usize::MAX, 4), (1, 4)] {
        assert_eq!(
            complete(writer.run(3, start, size, 0)),
            Err(Error::Geometry)
        );
    }
    assert_eq!(wire.time, 0);
}

#[test]
fn ram_faults_abort_without_replaying_commands() {
    for fault in [
        Fault::BadHelper,
        Fault::Busy,
        Fault::BadCompletion,
        Fault::Status,
        Fault::Short,
        Fault::BadChecksum,
        Fault::BadData,
        Fault::Disconnect,
    ] {
        let mut wire = Monitor::new(fault);
        let result = complete(Ram::new(&mut wire).read_flash(0x4000, &mut [0; 512]));
        assert!(wire.injected, "missed fault {fault:?}");
        assert!(result.is_err(), "accepted {fault:?}");
        assert_eq!(
            wire.transfers.len(),
            usize::from(fault != Fault::BadHelper),
            "{fault:?}"
        );
    }
}

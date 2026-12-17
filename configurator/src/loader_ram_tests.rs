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
}

struct Monitor {
    ram: Vec<u8>,
    pending: Option<(usize, usize)>,
    time: u64,
    fault: Fault,
    injected: bool,
    transfers: Vec<(usize, usize)>,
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
        assert_eq!(cmd, 3, "export attempted a non-read mailbox command");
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
        let mut sum = 0u32;
        for (i, word) in self.bytes(DATA, n as usize).chunks_exact_mut(4).enumerate() {
            for (j, b) in word.iter_mut().enumerate() {
                *b = flash_byte(addr as usize + 4 * i + j);
            }
            sum = sum.rotate_left(5) ^ u32::from_le_bytes(word.try_into().unwrap());
        }
        self.injected = self.fault != Fault::None;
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
        panic!("unexpected version request")
    }

    async fn exchange(&mut self, command: &str, reply: &mut [u8]) -> Result<(), Error> {
        self.time += 1;
        assert!(self.time < 120_000, "unbounded monitor polling");
        assert!(self.pending.is_none(), "missing binary payload");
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

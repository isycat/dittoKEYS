//! SAMD51 USB device banks, host control transfers and 1 ms interrupt polling.
//! The v12 path taps the keyboard class report before its asynchronous USB send.
use crate::{Cpu, Packet, Reg, Scenario, hid, remote, word};
const USB: u64 = 0x41000000;

pub(super) fn qmk_exchange(cpu: &mut Cpu, request: [u8; 32], expected: [u8; 32]) {
    // v12 udi_hid_raw_report_rcvd(status=OK, nb_rcvd=32, ep unused)
    // receives into 0x200023a0. Check the callback and its literal first.
    assert_eq!(
        cpu.mem_read_as_vec(0xd04c, 8).unwrap(),
        [0x20, 0xb9, 0x20, 0x29, 2, 0xd1, 2, 0x48]
    );
    assert_eq!(crate::word(cpu, 0xd05c), 0x200023a0);
    cpu.mem_write(0x200023a0, &request).unwrap();
    let ctx = cpu.context();
    cpu.get_data_mut().irq_deadline = cpu.get_data().count + 100_000;
    cpu.set_reg(Reg::R0, 0);
    cpu.set_reg(Reg::R1, 32);
    cpu.set_reg(Reg::R2, 0);
    cpu.set_reg(Reg::Lr, 0x1001);
    cpu.run(0xd04d, 0x1000, None).unwrap();
    assert_eq!(cpu.reg(Reg::Pc), 0x1000);
    assert_eq!(cpu.mem_read_as_vec(0x200023a0, 32).unwrap(), expected);
    cpu.restore(ctx);
    cpu.get_data_mut().irq_deadline = 0;
}

const DEVICE: [[u8; 8]; 5] = [
    [0x80, 6, 0, 1, 0, 0, 18, 0],     // GET_DESCRIPTOR(Device)
    [0, 5, 7, 0, 0, 0, 0, 0],         // SET_ADDRESS
    [0x80, 6, 0, 2, 0, 0, 255, 0],    // GET_DESCRIPTOR(Configuration)
    [0, 9, 1, 0, 0, 0, 0, 0],         // SET_CONFIGURATION
    [0x81, 6, 0, 0x22, 0, 0, 255, 0], // GET_DESCRIPTOR(Keyboard report)
];
const SERIAL: [u8; 8] = [0x80, 6, 3, 3, 9, 4, 255, 0]; // String 3, en-US
#[derive(Clone, Copy, Debug, Default)]
enum Phase {
    #[default]
    Reset,
    Request(usize),
    In(usize),
    StatusOut(usize),
    Ready,
    LedData,
    LedStatus,
}
#[derive(Default, Debug)]
pub(super) struct Host {
    pub(super) transfer: Option<crate::transfer::Transfer>,
    phase: Phase,
    ready: [u8; 8],
    flags: [u8; 8],
    intflag: u16,
    fsm: u8,
    done: [u64; 8],
    next: u64,
    data: Vec<u8>,
    pub(super) locks: u8,
    pub(super) due: Option<u64>,
    pub(super) lock_writes: u8,
    raw_out: u8,
    raw_in: u8,
    consumer_in: u8,
    nkro_in: u8,
    pub(super) nkro: Vec<(u64, [u8; 29])>,
    pub(super) raw_count: usize,
    lighting: bool,
    setup_packets: usize,
    raw_sent: usize,
    raw_limit: usize,
    next_raw: u64,
    frame: u64,
    hid: bool,
    remote: bool,
    pub(super) requests: Vec<u64>,
    reconnected: bool,
    serial: bool,
    pub(super) via: bool,
    pub(super) native: bool,
    expected: Option<(bool, bool)>,
    prev_num: bool,
}
impl Host {
    pub(super) fn sweep(&mut self, s: &crate::sweep::Sweep) {
        self.raw_limit = self.setup_packets + s.requests.len();
    }
    pub(super) fn new(frame: u64, traffic: bool, scenario: Scenario) -> Self {
        let expected = std::env::var_os("CTRL_EXPECT_PROTOCOL").map(|mode| {
            assert!(
                scenario == Scenario::Basic && std::env::var_os("CTRL_STORAGE").is_none(),
                "CTRL_EXPECT_PROTOCOL requires a baseline replay"
            );
            match mode.to_str() {
                Some("native") => (false, true),
                Some("via") => (true, false),
                Some("both") => (true, true),
                _ => panic!("expected CTRL_EXPECT_PROTOCOL=native, via or both"),
            }
        });
        Self {
            expected,
            frame,
            fsm: 2,
            hid: scenario == Scenario::Hid,
            remote: scenario == Scenario::Remote,
            lighting: scenario == Scenario::Lighting,
            setup_packets: if scenario == Scenario::Bench {
                crate::lighting::SETUP_PACKETS
            } else {
                0
            },
            raw_limit: if let Some((via, native)) = expected {
                // Add the app handshake, then try the disabled protocol's
                // write command on single-protocol images.
                5 + usize::from(!via || !native)
            } else if scenario == Scenario::Lighting {
                crate::lighting::COMMANDS.len()
            } else if traffic {
                644 + crate::lighting::SETUP_PACKETS
            } else {
                4 + if scenario == Scenario::Bench {
                    crate::lighting::SETUP_PACKETS
                } else {
                    0
                }
            },
            next_raw: 100_000,
            ..Default::default()
        }
    }
    fn setup(&self, n: usize) -> Option<hid::Request> {
        if let Some(packet) = DEVICE.get(n) {
            return Some((0, *packet, &[]));
        }
        let mut i = n - DEVICE.len();
        if self.serial {
            if i == 0 {
                return Some((0, SERIAL, &[]));
            }
            i -= 1;
        }
        if self.remote {
            return remote::REQUESTS.get(i).copied();
        }
        if !self.hid {
            return None;
        }
        let script = if self.reconnected {
            hid::AFTER
        } else {
            hid::BEFORE
        };
        script.get(i).copied()
    }
    pub(super) fn start(&mut self, epoch: u64) {
        // Keep the frame phase identical relative to the first stimulus,
        // independently of the accelerated power-up of each firmware.
        self.frame = (self.frame + epoch) % 1000;
    }
    pub(super) fn arrival(&self, now: u64) -> u64 {
        now + 1000 - ((now + 1000 - self.frame) % 1000)
    }
    pub(super) fn keyboard_busy(&self, now: u64) -> bool {
        self.done[1] > now
    }
    pub(super) fn queue_in(&mut self, ep: usize, now: u64) {
        assert!(self.done[ep] <= now, "IN overwrite");
        self.done[ep] = if ep == 0 { now + 1 } else { self.arrival(now) };
    }
    pub(super) fn observe(&mut self, packet: Packet, now: u64) {
        let down = packet[2..].contains(&0x53);
        if down && !self.prev_num {
            assert_eq!(packet[0] & 0x11, 0, "Ctrl+Num Lock would emit Pause");
            self.locks ^= 1;
            self.due = Some(now + 10_000);
        }
        self.prev_num = down;
    }
    pub(super) fn verify(&self) {
        assert!(
            matches!(self.phase, Phase::Ready),
            "USB host stuck {self:?}"
        );
        if let Some(t) = &self.transfer {
            return t.verify();
        }
        assert!(!self.hid || self.reconnected);
        assert_eq!(self.raw_count, self.raw_limit, "missing raw HID replies");
        println!("{} raw HID replies", self.raw_count);
        assert!(self.via || self.native, "no recognized protocol");
        if let Some(expected) = self.expected {
            assert_eq!(
                (self.via, self.native),
                expected,
                "wrong protocol flags (VIA, native)"
            );
        }
        println!(
            "USB device configured, VIA {}, native {}, {} lock updates",
            self.via, self.native, self.lock_writes
        );
    }
}
fn bank(cpu: &Cpu, ep: usize, input: bool) -> u64 {
    word(cpu, USB + 0x24) as u64 + ep as u64 * 32 + if input { 16 } else { 0 }
}
fn out(cpu: &mut Cpu, ep: usize, data: &[u8], setup: bool) {
    let b = bank(cpu, ep, false);
    let dst = word(cpu, b);
    let size = (word(cpu, b + 4) & !0x3fff) | data.len() as u32;
    if !data.is_empty() {
        cpu.mem_write(dst as u64, data).unwrap();
    }
    cpu.mem_write(b + 4, &size.to_le_bytes()).unwrap();
    let h = &mut cpu.get_data_mut().usb;
    assert_eq!(h.ready[ep] & 64, 0, "overwrite pending OUT transfer");
    h.ready[ep] |= 64;
    h.flags[ep] |= if setup { 16 } else { 1 };
}
fn config(h: &mut Host) {
    let bytes = &h.data;
    assert_eq!(bytes[1], 2);
    assert_eq!(
        bytes.len(),
        u16::from_le_bytes([bytes[2], bytes[3]]) as usize
    );
    assert_eq!(bytes[4], 4);
    if h.remote {
        assert_ne!(bytes[7] & 32, 0, "missing remote wake capability");
    }
    let mut i = 0;
    let mut next_interface = 0;

    while i < bytes.len() {
        let len = usize::from(bytes[i]);
        assert!(len >= 2);
        let d = &bytes[i..i + len];
        match d[1] {
            4 => {
                let interface = d[2];
                assert_eq!(interface, next_interface, "HID interface order");
                next_interface += 1;
                assert_eq!(d[5], 3);
                if interface == 0 {
                    assert_eq!(&d[6..8], &[1, 1])
                }
            }
            5 if d[4] == 2 && d[2] & 0x80 != 0 => h.consumer_in = d[2] & 0x7f,
            5 if d[4] == 29 && d[2] & 0x80 != 0 => h.nkro_in = d[2] & 0x7f,
            5 if d[4] == 32 => {
                if d[2] & 0x80 != 0 {
                    h.raw_in = d[2] & 0x7f
                } else {
                    h.raw_out = d[2]
                }
            }
            _ => {}
        }
        i += len;
    }
    assert_eq!(next_interface, bytes[4]);
    assert!(h.raw_out != 0 && h.raw_in != 0 && h.consumer_in != 0 && h.nkro_in != 0);
}
fn input(cpu: &mut Cpu, ep: usize) {
    let b = bank(cpu, ep, true);
    let size = word(cpu, b + 4) & 0x3fff;
    let bytes = if size == 0 {
        vec![]
    } else {
        cpu.mem_read_as_vec(word(cpu, b) as u64, size as usize)
            .unwrap()
    };
    let m = cpu.get_data_mut();
    let now = m.time_us();
    let h = &mut m.usb;
    h.queue_in(ep, now);
    if ep == 0 {
        match h.phase {
            Phase::In(n) => {
                let (_, setup, expected) = h.setup(n).unwrap();
                if setup[0] & 0x80 == 0 {
                    assert!(bytes.is_empty());
                    h.phase = Phase::Request(n + 1)
                } else {
                    h.data.extend(&bytes);
                    if bytes.len() < 64 {
                        match n {
                            0 => {
                                assert_eq!(h.data.len(), 18);
                                assert_eq!(&h.data[8..12], &[0xd8, 4, 0xd2, 0xee]);
                                assert!(matches!(h.data[16], 0 | 3));
                                if h.reconnected {
                                    assert_eq!(h.serial, h.data[16] != 0, "iSerialNumber changed");
                                }
                                h.serial = h.data[16] != 0;
                                if let Some((_, native)) = h.expected {
                                    assert_eq!(h.serial, native, "unexpected iSerialNumber");
                                }
                            }
                            2 => config(h),
                            4 => assert_eq!(&h.data[..4], &[5, 1, 9, 6]),
                            _ if setup == SERIAL => {
                                // Pin both board identities across resets and firmware variants.
                                let serial = if h.hid {
                                    b"2CB4192AC1185732"
                                } else {
                                    b"2CB42C2AC118777B"
                                };
                                assert_eq!(h.data.len(), 34);
                                assert_eq!(h.data[..2], [34, 3]);
                                for (&digit, pair) in serial.iter().zip(h.data[2..].chunks_exact(2))
                                {
                                    assert_eq!(pair, [digit, 0], "USB serial changed");
                                }
                            }
                            _ => assert_eq!(h.data, expected, "control response {setup:02x?}"),
                        }
                        h.phase = Phase::StatusOut(n);
                    }
                }
            }
            Phase::LedStatus => {
                assert!(bytes.is_empty());
                h.phase = Phase::Ready;
                h.lock_writes += 1;
            }
            _ => panic!("unexpected control IN {:?}", h.phase),
        }
    } else if ep == 1 {
        m.report(bytes.try_into().unwrap());
    } else if ep == usize::from(h.nkro_in) {
        h.nkro.push((now - m.epoch, bytes.try_into().unwrap()));
    } else if ep == usize::from(h.consumer_in) {
        assert_eq!(bytes.len(), 2);
        m.consumer(u16::from_le_bytes([bytes[0], bytes[1]]));
    } else if ep == usize::from(h.raw_in) {
        assert_eq!(bytes.len(), 32);
        if let Some(t) = &mut h.transfer {
            if bytes[0] == 0xd5 {
                m.nvm.acknowledge(h.done[ep] - m.epoch);
            }
            return t.reply(&bytes);
        }
        if h.lighting || h.raw_count < h.setup_packets {
            assert_eq!(bytes, crate::lighting::reply(h.raw_count));
            h.via = true;
            h.raw_count += 1;
            return;
        }
        if let Some(s) = &mut m.sweep {
            assert_eq!(bytes, crate::sweep::reply());
            s.respond(now - m.epoch);
            h.raw_count += 1;
            return;
        }
        match if h.expected.is_some() {
            h.raw_count
        } else {
            (h.raw_count - h.setup_packets) % 4
        } {
            0 => {
                h.via = bytes[0] == 1;
                if h.via {
                    assert_eq!(&bytes[..3], &[1, 0, 12]);
                } else {
                    assert_eq!(bytes[0], 255)
                }
            }
            1 => {
                h.native = bytes[0] == 0xd1;
                if h.native {
                    assert_eq!(&bytes[..5], &[0xd1, 0, 0, 0, 27]);
                } else {
                    assert_eq!(bytes[0], 255)
                }
            }
            2 => {
                if h.via {
                    assert_eq!(&bytes[0..2], &[0x11, 5])
                } else {
                    assert_eq!(bytes[0], 0xff)
                }
            }
            3 => {
                if h.via {
                    assert_eq!(&bytes[..6], &[4, 0, 3, 1, 0, 4])
                } else {
                    assert_eq!(bytes[0], 0xff)
                }
            }
            4 if h.native => {
                assert_eq!(bytes[0], 0xd0);
                assert_eq!(&bytes[1..13], isycat::protocol::SIGNATURE);
                assert_eq!(bytes[13], isycat::VERSION);
                assert_eq!(bytes[18..20], (isycat::SIZE as u16).to_le_bytes());
                assert_eq!(bytes[20..24], isycat::protocol::LAYOUT_ID.to_le_bytes());
                assert_eq!(bytes[28] & 7, 7);
            }
            4 | 5 => assert_eq!(bytes[0], 0xff, "disabled protocol accepted a request"),
            _ => panic!("extra raw HID reply"),
        }
        h.raw_count += 1;
    }
}
fn poll(cpu: &mut Cpu) {
    let now = cpu.get_data().time_us();
    let timed = cpu.get_data().elapsed_us();
    let state = link_state(cpu);
    let m = cpu.get_data_mut();
    let h = &mut m.usb;
    if let Some(state) = state {
        if state != h.fsm {
            h.fsm = state;
            h.intflag |= match state {
                4 => 1,
                8 => 1 << 9,
                32 => 64,
                16 => 16,
                2 => 32,
                _ => unreachable!(),
            };
        }
        if state != 2 {
            return;
        }
    }
    if h.lighting && h.locks != crate::lighting::locks(timed) {
        h.locks = crate::lighting::locks(timed);
        h.due = Some(now);
    }
    for ep in 0..8 {
        if h.done[ep] != 0 && now >= h.done[ep] {
            h.done[ep] = 0;
            h.ready[ep] &= !128;
            h.flags[ep] |= 2;
        }
    }
    if h.next > now || h.done[0] != 0 || h.flags[0] != 0 || h.ready[0] & 64 != 0 {
        return;
    }
    h.next = now + 1;
    match h.phase {
        Phase::Reset => {
            h.intflag |= 8;
            h.phase = Phase::Request(0);
        }
        Phase::Request(n) => {
            let Some((at, packet, _)) = h.setup(n) else {
                h.phase = Phase::Ready;
                return;
            };
            if timed < at {
                return;
            }
            h.phase = Phase::In(n);
            h.data.clear();
            out(cpu, 0, &packet, true);
        }
        Phase::StatusOut(n) => {
            h.phase = Phase::Request(n + 1);
            out(cpu, 0, &[], false)
        }
        Phase::Ready => {
            if h.hid && !h.reconnected && timed >= hid::RESET_US {
                h.reconnected = true;
                h.done = [0; 8];
                h.ready = [0; 8];
                h.flags = [0; 8];
                h.phase = Phase::Reset;
            } else if h.due.is_some_and(|t| t <= now) {
                h.due = None;
                h.phase = Phase::LedData;
                out(cpu, 0, &[0x21, 9, 0, 2, 0, 0, 1, 0], true);
            } else if let Some(t) = &mut h.transfer {
                let ep = h.raw_out as usize;
                if h.ready[ep] & 64 == 0
                    && h.done[h.raw_in as usize] == 0
                    && let Some(packet) = t.request(timed)
                {
                    out(cpu, ep, &packet, false);
                }
            } else if h.lighting || h.raw_sent < h.setup_packets {
                if h.raw_sent < h.raw_limit
                    && timed >= crate::lighting::due(h.raw_sent)
                    && h.raw_count == h.raw_sent
                    && h.done[h.raw_in as usize] == 0
                    && h.ready[h.raw_out as usize] & 64 == 0
                {
                    let packet = crate::lighting::packet(h.raw_sent);
                    h.raw_sent += 1;
                    let ep = h.raw_out as usize;
                    out(cpu, ep, &packet, false);
                }
            } else if let Some(s) = &m.sweep {
                if s.due(timed)
                    && h.raw_count == h.raw_sent
                    && h.done[h.raw_in as usize] == 0
                    && h.ready[h.raw_out as usize] & 64 == 0
                {
                    h.raw_sent += 1;
                    let ep = h.raw_out as usize;
                    out(cpu, ep, &crate::sweep::request(), false);
                }
            } else if timed >= h.next_raw
                && h.raw_sent < h.raw_limit
                && h.raw_count == h.raw_sent
                && h.done[h.raw_in as usize] == 0
                && h.ready[h.raw_out as usize] & 64 == 0
            {
                h.next_raw = timed + 1000;
                let mut packet = [0; 32];
                match (h.expected, h.raw_sent) {
                    (Some(_), 4) => packet[0] = 0xd0,
                    (Some((false, true)), 5) => packet[..6].copy_from_slice(&[5, 0, 3, 1, 0, 5]),
                    (Some((true, false)), 5) => {
                        packet[..2].copy_from_slice(&[0xd2, 1]);
                        packet[2..14].copy_from_slice(isycat::protocol::SIGNATURE);
                    }
                    _ => packet[..4].copy_from_slice(
                        &[[1, 0, 0, 0], [0xd1, 0, 0, 0], [0x11, 0, 0, 0], [4, 0, 3, 1]]
                            [(h.raw_sent - h.setup_packets) % 4],
                    ),
                }
                h.raw_sent += 1;
                let ep = h.raw_out as usize;
                out(cpu, ep, &packet, false);
            }
        }
        Phase::LedData => {
            h.phase = Phase::LedStatus;
            let bits = h.locks;
            out(cpu, 0, &[bits], false);
        }
        _ => {}
    }
}
fn link_state(cpu: &Cpu) -> Option<u8> {
    let m = cpu.get_data();
    match m.scenario {
        Scenario::Suspend => Some(crate::suspend::state(m.elapsed_us())),
        Scenario::Remote => Some(remote::state(m.elapsed_us(), &m.usb.requests)),
        _ => None,
    }
}
pub(super) fn access(cpu: &mut Cpu, write: bool, address: u64, value: u32) {
    if !write
        && address == USB + 0xd
        && let Some(state) = link_state(cpu)
    {
        cpu.mem_write(address, &[state]).unwrap();
    }
    if cpu.get_data().qmk || cpu.get_data().warmup == 0 {
        return;
    }
    let offset = address - USB;
    if offset == 8 && write && value & 2 != 0 {
        let us = cpu.get_data().elapsed_us();
        assert!(
            cpu.get_data().usb.remote && link_state(cpu) == Some(4),
            "unexpected UPRSM at {us}"
        );
        cpu.get_data_mut().usb.requests.push(us);
    }
    if offset == 8 && !write && cpu.get_data().usb.remote {
        let ctrlb = word(cpu, address) as u16 & !2;
        cpu.mem_write(address, &ctrlb.to_le_bytes()).unwrap();
    }
    if !write && offset == 0x1c {
        poll(cpu)
    }
    let h = &mut cpu.get_data_mut().usb;
    let v = value as u8;
    match offset {
        0x1c if write => h.intflag &= !(value as u16),
        0x1c => {
            let b = h.intflag.to_le_bytes();
            cpu.mem_write(address, &b).unwrap()
        }
        0x20 if !write => {
            let bits = h
                .flags
                .iter()
                .enumerate()
                .fold(0u8, |v, (i, f)| v | (u8::from(*f != 0) << i));
            cpu.mem_write(address, &[bits, 0]).unwrap()
        }
        0x100..0x200 => {
            let ep = ((offset - 0x100) / 32) as usize;
            match (offset & 31, write) {
                (4, true) => h.ready[ep] &= !v,
                (5, true) => {
                    h.ready[ep] |= v;
                    if v & 128 != 0 {
                        input(cpu, ep)
                    }
                }
                (6, false) => {
                    let b = h.ready[ep];
                    cpu.mem_write(address, &[b]).unwrap()
                }
                (7, true) => h.flags[ep] &= !v,
                (7, false) => {
                    let b = h.flags[ep];
                    cpu.mem_write(address, &[b]).unwrap()
                }
                _ => {}
            }
        }
        _ => {}
    }
}

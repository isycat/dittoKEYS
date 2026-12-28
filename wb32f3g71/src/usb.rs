//! WB32 indexed full-speed device registers. Interrupt flags are polled,
//! with all index + FIFO accesses serialized in one critical section.
use core::cell::Cell;
use cortex_m::interrupt::{self, Mutex};
use usb_device::{
    Result, UsbDirection, UsbError,
    bus::{PollResult, UsbBus, UsbBusAllocator},
    endpoint::{EndpointAddress, EndpointType},
};

const FADDR: usize = 0;
const POWER: usize = 1;
const INTRIN: usize = 2;
const INTROUT: usize = 4;
const INTRUSB: usize = 6;
const INTRINE: usize = 7;
const INTROUTE: usize = 9;
const INTRUSBE: usize = 11;
const INDEX: usize = 14;
const INMAXP: usize = 16;
const CSR0: usize = 17;
const INCSR: usize = 17;
const OUTMAXP: usize = 19;
const OUTCSR: usize = 20;
const COUNT: usize = 22;
const OUT_READY: u8 = 1;
const DATA_END: u8 = 8;
const SERVICE_OUT: u8 = 64;
const STALL: u8 = 32;

// Device-only module, entered through startup after exclusive ownership.
// FIFO registers have four-byte spacing but require byte accesses.
fn read(offset: usize) -> u8 {
    // SAFETY: all offsets come from the register constants or checked endpoints.
    unsafe { core::ptr::read_volatile((0x4001_4000 + offset) as *const u8) }
}
fn write(offset: usize, value: u8) {
    // SAFETY: mapped for the lifetime of the USB peripheral.
    unsafe { core::ptr::write_volatile((0x4001_4000 + offset) as *mut u8, value) }
}

#[derive(Default, Clone, Copy)]
enum Control {
    #[default]
    Setup,
    In(usize),
    Out(usize),
    StatusIn,
}
struct Device {
    input: [u16; 4],
    output: [u16; 4],
    control: Mutex<Cell<Control>>,
}

/// # Safety
/// Caller owns the initialized USB peripheral exclusively.
pub(super) unsafe fn allocator() -> UsbBusAllocator<impl UsbBus> {
    UsbBusAllocator::new(Device {
        input: [0; 4],
        output: [0; 4],
        control: Mutex::new(Cell::new(Control::Setup)),
    })
}

impl UsbBus for Device {
    const QUIRK_SET_ADDRESS_BEFORE_STATUS: bool = true;

    fn alloc_ep(
        &mut self,
        dir: UsbDirection,
        addr: Option<EndpointAddress>,
        kind: EndpointType,
        len: u16,
        _interval: u8,
    ) -> Result<EndpointAddress> {
        let slots = if dir == UsbDirection::In {
            &mut self.input
        } else {
            &mut self.output
        };
        let ep = match (kind, len) {
            (EndpointType::Control, 64) => 0,
            (EndpointType::Interrupt, 1..=64) => match addr {
                Some(a) if (1..=3).contains(&a.index()) => a.index(),
                Some(_) => return Err(UsbError::InvalidEndpoint),
                None => (1..=3)
                    .find(|i| slots[*i] == 0)
                    .ok_or(UsbError::EndpointOverflow)?,
            },
            _ => return Err(UsbError::Unsupported),
        };
        let actual = EndpointAddress::from_parts(ep, dir);
        if slots[ep] != 0 || addr.is_some_and(|a| a != actual) {
            return Err(UsbError::InvalidEndpoint);
        }
        slots[ep] = len;
        Ok(actual)
    }

    fn enable(&mut self) {
        write(INTRINE, 1);
        write(INTROUTE, 0);
        write(POWER, 1);
        write(INTRUSBE, 7);
    }

    fn reset(&self) {
        interrupt::free(|cs| {
            self.control.borrow(cs).set(Control::Setup);
            write(FADDR, 0);
            let (mut input, mut output) = (1, 0);
            for ep in 1..=3 {
                write(INDEX, ep as u8);
                if self.input[ep] != 0 {
                    write(INCSR + 1, 0);
                    write(INMAXP, self.input[ep].div_ceil(8) as u8);
                    write(INCSR, 64);
                    write(INCSR, 8);
                    write(INCSR, 8);
                    input |= 1 << ep;
                }
                if self.output[ep] != 0 {
                    write(OUTCSR + 1, 0);
                    write(OUTMAXP, self.output[ep].div_ceil(8) as u8);
                    write(OUTCSR, 128);
                    write(OUTCSR, 16);
                    write(OUTCSR, 16);
                    output |= 1 << ep;
                }
            }
            write(INDEX, 0);
            write(INTRINE, input);
            write(INTROUTE, output);
        })
    }

    fn set_device_address(&self, addr: u8) {
        write(FADDR, addr & 127)
    }
    fn write(&self, addr: EndpointAddress, bytes: &[u8]) -> Result<usize> {
        let ep = addr.index();
        if !addr.is_in() || ep >= 4 || self.input[ep] == 0 {
            return Err(UsbError::InvalidEndpoint);
        }
        if bytes.len() > usize::from(self.input[ep]) {
            return Err(UsbError::BufferOverflow);
        }
        interrupt::free(|cs| {
            let control = self.control.borrow(cs);
            write(INDEX, ep as u8);
            let command = if ep == 0 {
                match control.get() {
                    Control::StatusIn if bytes.is_empty() => {
                        // The hardware sends the status ZLP for SET requests.
                        write(CSR0, SERVICE_OUT | DATA_END);
                        control.set(Control::Setup);
                        return Ok(0);
                    }
                    Control::In(remaining) => {
                        let flags = read(CSR0);
                        if flags & 2 != 0 {
                            return Err(UsbError::WouldBlock);
                        }
                        if flags & OUT_READY != 0 {
                            write(CSR0, SERVICE_OUT)
                        }
                        let left = remaining.saturating_sub(bytes.len());
                        if bytes.len() < 64 || left == 0 {
                            control.set(Control::Setup);
                            2 | DATA_END
                        } else {
                            control.set(Control::In(left));
                            2
                        }
                    }
                    // usb-device may ask for a ZLP after an exact-length
                    // multiple of 64. DATA_END already completed that read.
                    Control::Setup if bytes.is_empty() => return Ok(0),
                    _ => return Err(UsbError::WouldBlock),
                }
            } else {
                if read(INCSR) & 1 != 0 {
                    return Err(UsbError::WouldBlock);
                }
                1
            };
            for &byte in bytes {
                write(32 + 4 * ep, byte)
            }
            write(INCSR, command);
            Ok(bytes.len())
        })
    }

    fn read(&self, addr: EndpointAddress, buf: &mut [u8]) -> Result<usize> {
        let ep = addr.index();
        if !addr.is_out() || ep >= 4 || self.output[ep] == 0 {
            return Err(UsbError::InvalidEndpoint);
        }
        interrupt::free(|cs| {
            let ctrl = self.control.borrow(cs);
            write(INDEX, ep as u8);
            let reg = if ep == 0 { CSR0 } else { OUTCSR };
            if read(reg) & OUT_READY == 0 {
                return Err(UsbError::WouldBlock);
            }
            let mut n = usize::from(read(COUNT));
            if ep != 0 {
                n |= usize::from(read(COUNT + 1)) << 8
            }
            if n > buf.len() {
                if ep == 0 {
                    write(CSR0, STALL | SERVICE_OUT)
                } else {
                    write(OUTCSR, 16)
                }
                return Err(UsbError::BufferOverflow);
            }
            for byte in &mut buf[..n] {
                *byte = read(32 + 4 * ep)
            }
            if ep != 0 {
                write(OUTCSR, read(OUTCSR) & !OUT_READY);
            } else if let Control::Out(remaining) = ctrl.get() {
                if n < 64 || n >= remaining {
                    ctrl.set(Control::StatusIn)
                } else {
                    ctrl.set(Control::Out(remaining - n));
                    write(CSR0, SERVICE_OUT)
                }
            } else if n == 8 {
                let len = usize::from(u16::from_le_bytes([buf[6], buf[7]]));
                if buf[0] & 128 != 0 {
                    ctrl.set(Control::In(len));
                } else if len == 0 {
                    ctrl.set(Control::StatusIn);
                } else {
                    ctrl.set(Control::Out(len));
                    write(CSR0, SERVICE_OUT);
                }
            } else {
                write(CSR0, SERVICE_OUT | STALL);
                return Err(UsbError::ParseError);
            }
            Ok(n)
        })
    }

    fn set_stalled(&self, addr: EndpointAddress, stalled: bool) {
        if addr.index() >= 4 {
            return;
        }
        interrupt::free(|cs| {
            write(INDEX, addr.index() as u8);
            if addr.index() == 0 {
                if stalled {
                    self.control.borrow(cs).set(Control::Setup);
                    write(CSR0, SERVICE_OUT | STALL);
                }
            } else if addr.is_in() {
                write(INCSR, if stalled { 16 } else { 64 });
            } else {
                write(OUTCSR, if stalled { 32 } else { 128 });
            }
        })
    }
    fn is_stalled(&self, addr: EndpointAddress) -> bool {
        if addr.index() >= 4 {
            return false;
        }
        interrupt::free(|_| {
            write(INDEX, addr.index() as u8);
            if addr.index() == 0 {
                read(CSR0) & STALL != 0
            } else if addr.is_in() {
                read(INCSR) & 16 != 0
            } else {
                read(OUTCSR) & 32 != 0
            }
        })
    }
    fn suspend(&self) {}
    fn resume(&self) {}
    fn poll(&self) -> PollResult {
        interrupt::free(|cs| {
            let flags = read(INTRUSB);
            if flags & 4 != 0 {
                return PollResult::Reset;
            }
            if flags & 2 != 0 {
                return PollResult::Resume;
            }
            if flags & 1 != 0 {
                return PollResult::Suspend;
            }
            let mut input = u16::from(read(INTRIN) & 15);
            // OUT flags clear on read. Check the FIFO so that a busy host
            // handler cannot lose an outstanding packet between polls.
            let _ = read(INTROUT);
            let mut output = 0;
            let mut setup = 0;
            for (ep, &size) in self.output.iter().enumerate().skip(1) {
                if size != 0 {
                    write(INDEX, ep as u8);
                    if read(OUTCSR) & OUT_READY != 0 {
                        output |= 1 << ep;
                    }
                }
            }
            write(INDEX, 0);
            let ctrl = self.control.borrow(cs);
            let state = read(CSR0);
            if state & 4 != 0 {
                write(CSR0, 0);
                ctrl.set(Control::Setup);
            }
            if state & 16 != 0 {
                write(CSR0, 128);
                ctrl.set(Control::Setup);
            }
            if state & OUT_READY != 0 {
                input &= !1;
                if matches!(ctrl.get(), Control::Out(_)) {
                    output |= 1
                } else {
                    setup = 1
                }
            }
            if input | output | setup == 0 {
                PollResult::None
            } else {
                PollResult::Data {
                    ep_out: output,
                    ep_in_complete: input,
                    ep_setup: setup,
                }
            }
        })
    }
}

use usb_device::{
    class_prelude::*,
    control::{Recipient, Request, RequestType},
};

pub const KEYBOARD: &[u8] = &[
    5, 1, 9, 6, 0xa1, 1, 5, 7, 0x19, 0xe0, 0x29, 0xe7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2,
    0x95, 1, 0x75, 8, 0x81, 1, 5, 8, 0x19, 1, 0x29, 5, 0x95, 5, 0x75, 1, 0x91, 2, 0x95, 3, 0x91, 1,
    5, 7, 0x19, 0, 0x29, 0xdf, 0x15, 0, 0x26, 0xdf, 0, 0x95, 6, 0x75, 8, 0x81, 0, 0xc0,
];
pub const NKRO: &[u8] = &[
    5, 1, 9, 6, 0xa1, 1, 5, 7, 0x19, 0xe0, 0x29, 0xe7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2,
    0x19, 0, 0x29, 0xdf, 0x95, 0xe0, 0x81, 2, 5, 8, 0x19, 1, 0x29, 5, 0x95, 5, 0x91, 2, 0x95, 3,
    0x91, 1, 0xc0,
];
pub const CONSUMER: &[u8] = &[
    5, 12, 9, 1, 0xa1, 1, 0x15, 0, 0x26, 0xff, 3, 0x19, 0, 0x2a, 0xff, 3, 0x75, 16, 0x95, 1, 0x81,
    0, 0xc0,
];
pub const RAW: &[u8] = &[
    6, 0x60, 0xff, 9, 0x61, 0xa1, 1, 9, 0x62, 0x15, 0, 0x26, 0xff, 0, 0x75, 8, 0x95, 32, 0x81, 2,
    9, 0x63, 0x91, 2, 0xc0,
];

pub struct Hid<'a, B: UsbBus> {
    id: InterfaceNumber,
    input: EndpointIn<'a, B>,
    output: Option<EndpointOut<'a, B>>,
    descriptor: &'static [u8],
    boot: bool,
    protocol: u8,
    idle: u8,
    last_sent: u32,
    pub lights: Option<u8>,
    request: Option<[u8; 32]>,
    pub pending: Option<[u8; 32]>,
    last: [u8; 32],
    len: usize,
}
impl<'a, B: UsbBus> Hid<'a, B> {
    pub fn new(bus: &'a UsbBusAllocator<B>, descriptor: &'static [u8], len: u16) -> Self {
        let boot = descriptor == KEYBOARD;
        Self {
            id: bus.interface(),
            input: bus.interrupt(len, 1),
            output: (descriptor == RAW).then(|| bus.interrupt(32, 1)),
            descriptor,
            boot,
            protocol: 1,
            idle: 0,
            last_sent: 0,
            lights: None,
            request: None,
            pending: None,
            last: [0; 32],
            len: len as usize,
        }
    }
    pub fn send(&mut self, bytes: &[u8]) -> bool {
        if bytes.len() != self.len {
            return false;
        }
        if self.input.write(bytes) == Ok(bytes.len()) {
            self.last[..self.len].copy_from_slice(bytes);
            true
        } else {
            false
        }
    }
    pub fn boot_protocol(&self) -> bool {
        self.boot && self.protocol == 0
    }
    pub fn report(&mut self, now: u32, bytes: &[u8]) -> bool {
        if self.send(bytes) {
            self.last_sent = now;
            true
        } else {
            false
        }
    }
    /// HID Set_Idle uses four-millisecond units. Zero means changes only.
    pub fn repeat_if_due(&mut self, now: u32) {
        if self.idle != 0 && now.wrapping_sub(self.last_sent) >= u32::from(self.idle) * 4 {
            let last = self.last;
            self.report(now, &last[..self.len]);
        }
    }
    /// Keep a request queued until the application is ready to handle it.
    /// A USB reset discards both directions of the exchange.
    pub fn receive(&mut self, ready: impl FnOnce(u8) -> bool) -> Option<[u8; 32]> {
        if self.pending.is_some() {
            return None;
        }
        if self.request.is_none() {
            let mut packet = [0; 32];
            if self
                .output
                .as_ref()
                .is_some_and(|ep| ep.read(&mut packet) == Ok(32))
            {
                self.request = Some(packet);
            }
        }
        if ready(self.request?[0]) {
            self.request.take()
        } else {
            None
        }
    }
    pub fn flush(&mut self) {
        if let Some(reply) = self.pending
            && self.send(&reply)
        {
            self.pending = None
        }
    }
    fn hid(&self) -> [u8; 7] {
        [0x11, 1, 0, 1, 0x22, self.descriptor.len() as u8, 0]
    }
    fn matches(&self, r: &Request) -> bool {
        r.recipient == Recipient::Interface && r.index == u8::from(self.id) as u16
    }
}
impl<B: UsbBus> UsbClass<B> for Hid<'_, B> {
    fn get_configuration_descriptors(&self, w: &mut DescriptorWriter) -> usb_device::Result<()> {
        w.interface(self.id, 3, self.boot as u8, self.boot as u8)?;
        w.write(0x21, &self.hid())?;
        w.endpoint(&self.input)?;
        if let Some(ep) = &self.output {
            w.endpoint(ep)?
        }
        Ok(())
    }
    fn reset(&mut self) {
        self.request = None;
        self.pending = None;
        self.protocol = 1;
        self.idle = 0;
        self.last_sent = 0;
        self.last.fill(0);
        self.lights = None;
    }
    fn control_in(&mut self, x: ControlIn<B>) {
        let r = x.request();
        if !self.matches(r) {
            return;
        }
        let _ = match (r.request_type, r.request, r.value >> 8) {
            (RequestType::Standard, 6, 0x22) => x.accept_with_static(self.descriptor),
            (RequestType::Standard, 6, 0x21) => {
                let mut b = [9, 0x21, 0, 0, 0, 0, 0, 0, 0];
                b[2..].copy_from_slice(&self.hid());
                x.accept_with(&b)
            }
            (RequestType::Class, 1, 1) => x.accept_with(&self.last[..self.len]),
            (RequestType::Class, 2, _) => x.accept_with(&[self.idle]),
            (RequestType::Class, 3, _) if self.boot => x.accept_with(&[self.protocol]),
            _ => return,
        };
    }
    fn control_out(&mut self, x: ControlOut<B>) {
        let r = x.request();
        if !self.matches(r) || r.request_type != RequestType::Class {
            return;
        }
        match r.request {
            9 if r.value >> 8 == 2
                && x.data().len() == 1
                && (self.boot || self.descriptor == NKRO) =>
            {
                self.lights = Some(x.data()[0])
            }
            10 => self.idle = (r.value >> 8) as u8,
            11 if self.boot && r.value <= 1 => self.protocol = r.value as u8,
            _ => return,
        }
        let _ = x.accept();
    }
}

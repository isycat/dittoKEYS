//! Full-speed boot keyboard, consumer controls and optional VIA raw HID.
//! The interrupt IN endpoints all use a one millisecond interval.
use usb_device::{
    class_prelude::*,
    control::{Recipient, RequestType},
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
    sent: u32,
    leds: u8,
    last: [u8; 32],
    len: usize,
    request: Option<[u8; 32]>,
    reply: Option<[u8; 32]>,
}

impl<'a, B: UsbBus> Hid<'a, B> {
    fn new(bus: &'a UsbBusAllocator<B>, descriptor: &'static [u8], len: u16) -> Self {
        Self {
            id: bus.interface(),
            input: bus.interrupt(len, 1),
            output: (descriptor == RAW).then(|| bus.interrupt(32, 1)),
            descriptor,
            boot: descriptor == KEYBOARD || descriptor == NKRO,
            protocol: 1,
            idle: 0,
            sent: 0,
            leds: 0,
            last: [0; 32],
            len: len.into(),
            request: None,
            reply: None,
        }
    }
    pub fn keyboard(bus: &'a UsbBusAllocator<B>) -> Self {
        Self::new(bus, KEYBOARD, 8)
    }
    /// Modifier byte followed by 224 usage bits in report protocol.
    /// Hosts selecting boot protocol receive conventional 8-byte reports.
    pub fn keyboard_nkro(bus: &'a UsbBusAllocator<B>) -> Self {
        Self::new(bus, NKRO, 29)
    }
    pub fn boot_protocol(&self) -> bool {
        self.boot && self.protocol == 0
    }
    fn select_protocol(&mut self, protocol: u8) {
        if self.descriptor == NKRO && protocol != self.protocol {
            self.len = if protocol == 0 { 8 } else { 29 };
            self.last.fill(0);
        }
        self.protocol = protocol;
    }
    pub fn consumer(bus: &'a UsbBusAllocator<B>) -> Self {
        Self::new(bus, CONSUMER, 2)
    }
    pub fn raw(bus: &'a UsbBusAllocator<B>) -> Self {
        Self::new(bus, RAW, 32)
    }

    pub fn lock_lights(&self) -> u8 {
        self.leds
    }

    /// Return false on endpoint backpressure so the caller can retry later.
    pub fn send(&mut self, now_ms: u32, report: &[u8]) -> bool {
        if report.len() != self.len || self.input.write(report) != Ok(self.len) {
            return false;
        }
        self.sent = now_ms;
        self.last[..self.len].copy_from_slice(report);
        true
    }

    /// The host specifies an idle period in four-millisecond units.
    pub fn repeat_if_due(&mut self, now_ms: u32) {
        if self.output.is_none()
            && self.idle != 0
            && now_ms.wrapping_sub(self.sent) >= u32::from(self.idle) * 4
        {
            let last = self.last;
            self.send(now_ms, &last[..self.len]);
        }
    }

    /// Handle one VIA command at a time. A busy host cannot cause an edit
    /// to be applied twice, or a later response to overwrite an earlier one.
    pub fn exchange(&mut self, now_ms: u32, handle: impl FnOnce(&mut [u8; 32])) {
        let Some(endpoint) = &self.output else { return };
        if self.reply.is_none() {
            let mut packet = [0; 32];
            if let Some(request) = self.request.take() {
                packet = request
            } else if endpoint.read(&mut packet) != Ok(32) {
                return;
            }
            handle(&mut packet);
            self.reply = Some(packet);
        }
        if let Some(reply) = self.reply
            && self.send(now_ms, &reply)
        {
            self.reply = None;
        }
    }
    fn header(&self) -> [u8; 7] {
        [0x11, 1, 0, 1, 0x22, self.descriptor.len() as u8, 0]
    }
}

impl<B: UsbBus> UsbClass<B> for Hid<'_, B> {
    fn get_configuration_descriptors(&self, w: &mut DescriptorWriter) -> usb_device::Result<()> {
        w.interface(self.id, 3, self.boot as u8, self.boot as u8)?;
        w.write(0x21, &self.header())?;
        w.endpoint(&self.input)?;
        if let Some(out) = &self.output {
            w.endpoint(out)?;
        }
        Ok(())
    }
    fn reset(&mut self) {
        self.select_protocol(1);
        self.idle = 0;
        self.sent = 0;
        self.leds = 0;
        self.last.fill(0);
        self.request = None;
        self.reply = None;
    }
    fn control_in(&mut self, x: ControlIn<B>) {
        let r = x.request();
        if r.recipient != Recipient::Interface || r.index != u16::from(u8::from(self.id)) {
            return;
        }
        let _ = match (r.request_type, r.request, r.value) {
            (RequestType::Standard, 6, 0x2200) => x.accept_with_static(self.descriptor),
            (RequestType::Standard, 6, 0x2100) => {
                let mut header = [0; 9];
                header[..2].copy_from_slice(&[9, 0x21]);
                header[2..].copy_from_slice(&self.header());
                x.accept_with(&header)
            }
            (RequestType::Class, 1, 0x100) => x.accept_with(&self.last[..self.len]),
            (RequestType::Class, 1, 0x200) if self.boot => x.accept_with(&[self.leds]),
            (RequestType::Class, 2, 0) => x.accept_with(&[self.idle]),
            (RequestType::Class, 3, 0) if self.boot => x.accept_with(&[self.protocol]),
            _ => return,
        };
    }
    fn control_out(&mut self, x: ControlOut<B>) {
        let r = x.request();
        if r.request_type != RequestType::Class
            || r.recipient != Recipient::Interface
            || r.index != u16::from(u8::from(self.id))
        {
            return;
        }
        match (r.request, r.value, x.data().len()) {
            (9, 0x200, 1) if self.boot => self.leds = x.data()[0],
            (9, 0x200, 32)
                if self.output.is_some() && self.request.is_none() && self.reply.is_none() =>
            {
                self.request = Some(x.data().try_into().unwrap())
            }
            (10, value, 0) if value & 255 == 0 => self.idle = (value >> 8) as u8,
            (11, value @ 0..=1, 0) if self.boot => self.select_protocol(value as u8),
            _ => return,
        }
        let _ = x.accept();
    }
}

/// Extend the wrapping DWT counter. Sample at least once per 59 seconds.
pub struct Clock {
    divisor: u64,
    previous: u32,
    elapsed: u64,
}
impl Clock {
    pub fn new(cpu_hz: u32) -> Self {
        Self {
            divisor: u64::from(cpu_hz / 1_000_000),
            previous: 0,
            elapsed: 0,
        }
    }
    pub fn sample(&mut self, cycles: u32) -> (u32, u32) {
        self.elapsed += u64::from(cycles.wrapping_sub(self.previous));
        self.previous = cycles;
        let us = self.elapsed / self.divisor;
        ((us / 1000) as u32, us as u32)
    }
}

#[test]
fn clock_survives_cycle_and_microsecond_wrap() {
    let mut clock = Clock::new(72_000_000);
    for n in 1u64..=100 {
        let total = n * 4_000_000_000;
        assert_eq!(
            clock.sample(total as u32),
            ((total / 72_000) as u32, (total / 72) as u32)
        );
    }
}

/// Run the generic example for the selected board and MCU.
///
/// # Safety
/// Invoke only from reset, with the matching board linker script and
/// exclusive ownership of all peripherals.
#[macro_export]
macro_rules! run_keyboard {
    ($board:ident,$mcu:ident) => {{
        use $board::{
            NAME, PID, RELEASE, VID, frames,
            input::Inputs,
            leds::Leds,
            runtime::{Keyboard, Output, Poll},
        };
        use $mcu::{
            bootloader,
            startup::{self, cycles, delay_us},
        };

        use $crate::hid::{Clock, Hid};
        use $crate::usb_device::prelude::*;

        // SAFETY: this is the only reset entry point, built for the board's
        // memory map with reserved request words. No interrupt handlers run.
        bootloader::enter_if_requested();
        // SAFETY: this program exclusively owns all peripherals from reset.
        let (mut io, bus) = startup::start().expect("clock startup failed");
        let mut keys = Hid::keyboard(&bus);
        let mut consumer = Hid::consumer(&bus);
        #[cfg(feature = "via")]
        let mut raw = Hid::raw(&bus);
        let mut device = UsbDeviceBuilder::new(&bus, UsbVidPid(VID, PID))
            .device_release(RELEASE)
            .max_packet_size_0(64)
            .unwrap()
            .strings(&[StringDescriptors::default()
                .manufacturer("Glorious")
                .product(NAME)])
            .unwrap()
            .build();
        let mut clock = Clock::new(startup::CPU_HZ);
        let mut keyboard = Keyboard::default();
        startup::attach(&mut io);
        let mut inputs = Inputs::new(io, delay_us);
        let mut lights = None;
        let mut leds = None;
        let mut connected = false;
        loop {
            device.poll(&mut [
                &mut keys,
                &mut consumer,
                #[cfg(feature = "via")]
                &mut raw,
            ]);
            let (ms, _) = clock.sample(cycles());
            if device.state() != UsbDeviceState::Configured {
                if connected {
                    keyboard.disconnect(&mut inputs);
                    if let Some(mut drivers) = leds.take() {
                        let _ = Leds::flush(&mut drivers, inputs.led_bus(), &frames(|_| [0; 3]));
                    }
                    lights = None;
                    connected = false;
                }
                continue;
            }
            if !connected {
                connected = true;
                leds = Leds::init(inputs.led_bus(), delay_us, $board::leds::MAX_CURRENT).ok();
            }
            #[cfg(feature = "via")]
            raw.exchange(ms, |p| {
                keyboard.via(p);
                if matches!(p[0], 5 | 6 | 0x13) {
                    lights = None;
                }
            });
            while keyboard.poll(ms, |out| match out {
                Output::Keyboard(k) => keys.send(ms, &k),
                Output::Consumer(c) => consumer.send(ms, &c),
                // SAFETY: this is an explicit action from a physical binding.
                // Startup consumes the request from the reserved SRAM words.
                Output::Action(0x7c00) => bootloader::request(),
                // The generic board map has no text slots or personal actions.
                Output::Text { .. } | Output::Action(_) => true,
            }) == Poll::Sent
            {}
            keys.repeat_if_due(ms);
            consumer.repeat_if_due(ms);
            let _ = keyboard.scan(&mut inputs, delay_us, || clock.sample(cycles()));
            let locks = keys.lock_lights();
            if lights != Some(locks)
                && let Some(drivers) = &mut leds
            {
                let frame = frames(|led| {
                    let code = led
                        .key
                        .and_then(|i| keyboard.map().resolve(0, i))
                        .map(|k| k.binding.code);
                    let bit = match code {
                        Some(0x53) => 1,
                        Some(0x39) => 2,
                        Some(0x47) => 4,
                        _ => 0,
                    };
                    if locks & bit != 0 { [255; 3] } else { [0; 3] }
                });
                if drivers.flush(inputs.led_bus(), &frame).is_ok() {
                    lights = Some(locks)
                }
            }
        }
    }};
}

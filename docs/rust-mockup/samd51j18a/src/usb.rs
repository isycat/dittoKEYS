//! USB HID link: keyboard (boot + NKRO), consumer/system, and a 32-byte raw
//! HID pipe for the config protocol (VIA and/or native).
//!
//! CHIP FIX, carried over from the QMK arm_atsam port: its `raw_hid_send()`
//! silently dropped a reply when the raw IN endpoint was still busy with the
//! previous one. VIA reads the keymap with a burst of requests, so whole runs
//! of keys came back shifted. Here every raw packet goes into a FIFO and is
//! only removed once the endpoint has accepted it. Nothing is ever dropped;
//! if the FIFO is full we stop reading OUT reports instead, so the host's own
//! flow control slows it down.

use heapless::Deque;
use keyboard_core::hid::{HostLeds, KeyboardReport};
use keyboard_core::hw::{HidLink, WouldBlock};
use usb_device::class_prelude::UsbBusAllocator;
use usb_device::prelude::*;
use usbd_hid::descriptor::SerializedDescriptor;
use usbd_hid::hid_class::{HIDClass, HidClassSettings, HidProtocol, HidSubClass, ProtocolModeConfig};

use crate::hal::usb::UsbBus;

const RAW_QUEUE: usize = 8;

pub struct Ids {
    pub vid: u16,
    pub pid: u16,
    pub release: u16,
    pub manufacturer: &'static str,
    pub product: &'static str,
    pub serial: Option<&'static str>,
}

pub struct UsbLink {
    dev: UsbDevice<'static, UsbBus>,
    kbd: HIDClass<'static, UsbBus>,
    extra: HIDClass<'static, UsbBus>,
    raw: HIDClass<'static, UsbBus>,
    raw_out: Deque<[u8; 32], RAW_QUEUE>,
    raw_in: Deque<[u8; 32], RAW_QUEUE>,
    leds: Option<HostLeds>,
}

impl UsbLink {
    /// `alloc` must be 'static (the board!() macro puts it in a `StaticCell`).
    pub fn new(alloc: &'static UsbBusAllocator<UsbBus>, ids: &Ids) -> Self {
        let kbd = HIDClass::new_with_settings(
            alloc,
            keyboard_core::hid::descriptors::KEYBOARD_NKRO, // boot-compatible first 8 bytes
            1,
            HidClassSettings {
                subclass: HidSubClass::Boot,
                protocol: HidProtocol::Keyboard,
                config: ProtocolModeConfig::DefaultBehavior,
                locale: Default::default(),
            },
        );
        let extra = HIDClass::new(alloc, keyboard_core::hid::descriptors::CONSUMER_SYSTEM, 1);
        let raw = HIDClass::new(alloc, keyboard_core::hid::descriptors::RAW_32, 1); // usage page 0xFF60, usage 0x61 (VIA)

        let dev = UsbDeviceBuilder::new(alloc, UsbVidPid(ids.vid, ids.pid))
            .strings(&[StringDescriptors::default()
                .manufacturer(ids.manufacturer)
                .product(ids.product)
                .serial_number(ids.serial.unwrap_or(""))])
            .unwrap()
            .device_release(ids.release)
            .max_power(500) // the CTRL's hub and LEDs need it; power is managed on top
            .unwrap()
            .build();

        Self { dev, kbd, extra, raw, raw_out: Deque::new(), raw_in: Deque::new(), leds: None }
    }

    /// Called from the USB interrupt (the macro binds `USB_OTHER/TRCPT0/TRCPT1`).
    pub fn on_interrupt(&mut self) {
        if !self.dev.poll(&mut [&mut self.kbd, &mut self.extra, &mut self.raw]) {
            self.flush_raw();
            return;
        }
        // Host -> keyboard: lock LED output report.
        let mut buf = [0u8; 1];
        if let Ok(n) = self.kbd.pull_raw_output(&mut buf) {
            if n == 1 {
                self.leds = Some(HostLeds {
                    num_lock: buf[0] & 1 != 0,
                    caps_lock: buf[0] & 2 != 0,
                    scroll_lock: buf[0] & 4 != 0,
                });
            }
        }
        // Host -> keyboard: config protocol request. Only read one if there is
        // room for it AND for its reply; otherwise leave it in the endpoint
        // (the host sees NAK and waits).
        if self.raw_in.len() + self.raw_out.len() < RAW_QUEUE {
            let mut pkt = [0u8; 32];
            if let Ok(32) = self.raw.pull_raw_output(&mut pkt) {
                let _ = self.raw_in.push_back(pkt);
            }
        }
        self.flush_raw();
    }

    /// Push queued raw replies while the IN endpoint accepts them.
    fn flush_raw(&mut self) {
        while let Some(pkt) = self.raw_out.front() {
            match self.raw.push_raw_input(pkt) {
                Ok(_) => { self.raw_out.pop_front(); }
                Err(UsbError::WouldBlock) => break, // still busy: keep it, retry next interrupt
                Err(_) => break,                    // bus reset etc.: keep it, the host will re-ask
            }
        }
    }
}

impl HidLink for UsbLink {
    fn keyboard(&mut self, r: &KeyboardReport) -> Result<(), WouldBlock> {
        let bytes = r.as_bytes(self.kbd.get_protocol_mode().is_boot());
        self.kbd.push_raw_input(bytes).map(drop).map_err(|_| WouldBlock)
    }

    fn consumer(&mut self, usage: u16) -> Result<(), WouldBlock> {
        let [lo, hi] = usage.to_le_bytes();
        self.extra.push_raw_input(&[keyboard_core::hid::REPORT_ID_CONSUMER, lo, hi]).map(drop).map_err(|_| WouldBlock)
    }

    fn raw_send(&mut self, pkt: &[u8; 32]) {
        critical_section::with(|_| {
            // Requests are only accepted while requests + replies fit, and each
            // request gets one reply, so this cannot overflow. Assert, never drop.
            self.raw_out.push_back(*pkt).expect("raw HID reply queue overflow");
            self.flush_raw();
        });
    }

    fn raw_recv(&mut self) -> Option<[u8; 32]> {
        critical_section::with(|_| self.raw_in.pop_front())
    }

    fn host_leds(&self) -> Option<HostLeds> {
        // Written from the USB interrupt; read under a critical section so a
        // half-updated report is never seen (core waits on Num Lock with this).
        critical_section::with(|_| self.leds)
    }

    fn configured(&self) -> bool {
        self.dev.state() == UsbDeviceState::Configured
    }
}

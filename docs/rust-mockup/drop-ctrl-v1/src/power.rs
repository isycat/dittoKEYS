//! CTRL-specific USB and power hardware.
//!
//! The CTRL has two USB-C ports behind a USB2422 hub and analog muxes, all
//! switched through a 16-bit shift register. At boot we find which port the
//! PC is on, route it upstream, and offer the other one as an extra
//! downstream port. We also watch the 5 V rail and lower the LED drivers'
//! current ceiling when the host port sags (weak laptop ports, hubs).
//!
//! Every CTRL needs this, whatever firmware it runs.

use crate::{settings, Extras};
use keyboard_core::keycode::Mods;
use keyboard_core::Ctx;

// 12-bit ADC levels on the 5 V sense divider (from Drop's original firmware).
const V5_HIGH: u16 = 2540; // above this, LEDs may use more current again
const V5_LOW: u16 = 2480;  // below this, roll LED current back
const V5_CAT: u16 = 2200;  // host port about to shut down: LEDs off, extra port off
const CC_ATTACHED: u16 = 400; // CC line level that means "something is plugged in"

pub struct Power {
    x: Extras,
    host_port: Port,
    v5_avg: u16,
    ceiling: u8,
    extra_on: bool,
    next_check_ms: u32,
}

#[derive(Copy, Clone, PartialEq)]
enum Port { One, Two }

impl Power {
    pub fn new(mut x: Extras) -> Self {
        let sr = &mut x.shift_register;
        // LED drivers out of reset, hub held in reset while we pick routes.
        sr.set(|b| { b.led_sdb_n = true; b.led_reset = false; b.hub_reset_n = false; b.up_mux_en_n = false; b.dn1_mux_en_n = false; });

        // The PC pulls CC up on its port (Rp), so that port reads higher.
        let host_port = if x.adc.con1_cc() > x.adc.con2_cc() { Port::One } else { Port::Two };
        sr.set(|b| {
            b.up_sel = host_port == Port::Two;  // upstream mux -> PC's port
            b.dn1_sel = host_port == Port::One; // downstream mux -> the other port
            b.hub_reset_n = true;
        });

        x.hub.configure(&usb2422::Config {
            vid: crate::board::hub::VID, pid: crate::board::hub::PID, did: crate::board::hub::RELEASE,
            manufacturer: crate::board::hub::MANUFACTURER, product: crate::board::hub::PRODUCT,
            max_power_ma: 500, port_swap: 0, non_removable: 0b01, // port 1 is the keyboard itself
        }).ok();
        x.hub.attach().ok();
        x.hub_active.set_high();
        x.shift_register.set(|b| b.hub_connect = true);

        let v5 = x.adc.vbus_5v();
        Self { x, host_port, v5_avg: v5, ceiling: crate::board::leds::MAX_CURRENT, extra_on: false, next_check_ms: 0 }
    }

    pub fn tick(&mut self, cx: &mut Ctx) {
        let now = cx.now().0;
        if now < self.next_check_ms { return; }
        self.next_check_ms = now + 5;

        // Smooth the 5 V reading: avg = 0.9 avg + 0.1 new
        let v5 = self.x.adc.vbus_5v();
        self.v5_avg = ((self.v5_avg as u32 * 9 + v5 as u32) / 10) as u16;

        let s = settings::usb(cx);
        let max = crate::board::leds::MAX_CURRENT;
        if self.v5_avg < V5_CAT {
            self.ceiling = 0;
            self.set_extra(false);
        } else if s.power_limit() && self.v5_avg < V5_LOW {
            self.ceiling = self.ceiling.saturating_sub(1);
        } else if self.v5_avg > V5_HIGH || !s.power_limit() {
            self.ceiling = (self.ceiling + 1).min(max);
        }
        cx.set_led_ceiling(self.ceiling);

        // Extra port: we advertise a source (Rp); a device pulls CC down (Rd).
        let other_cc = match self.host_port { Port::One => self.x.adc.con2_cc(), Port::Two => self.x.adc.con1_cc() };
        let want = match s.extra_port() {
            settings::usb::ExtraPort::AlwaysOn => true,
            settings::usb::ExtraPort::Auto => other_cc < CC_ATTACHED,
        };
        if self.v5_avg >= V5_CAT { self.set_extra(want); }
    }

    /// Fn+U with Ctrl+Shift held (so it can't be hit by accident).
    pub fn toggle_extra_port(&mut self, cx: &mut Ctx) {
        if !cx.mods_held(Mods::CTRL) || !cx.mods_held(Mods::SHIFT) { return; }
        let s = settings::usb(cx);
        let next = match s.extra_port() {
            settings::usb::ExtraPort::Auto => settings::usb::ExtraPort::AlwaysOn,
            settings::usb::ExtraPort::AlwaysOn => settings::usb::ExtraPort::Auto,
        };
        s.set_extra_port(next); // saved, and the app sees the change
    }

    /// Fn+I with Ctrl+Shift held.
    pub fn toggle_power_limit(&mut self, cx: &mut Ctx) {
        if !cx.mods_held(Mods::CTRL) || !cx.mods_held(Mods::SHIFT) { return; }
        let s = settings::usb(cx);
        s.set_power_limit(!s.power_limit());
    }

    fn set_extra(&mut self, on: bool) {
        if on == self.extra_on { return; }
        self.extra_on = on;
        let host = self.host_port;
        self.x.shift_register.set(|b| match host {
            Port::One => { b.vbus_2_en = on; b.src_2 = on; }
            Port::Two => { b.vbus_1_en = on; b.src_1 = on; }
        });
    }
}

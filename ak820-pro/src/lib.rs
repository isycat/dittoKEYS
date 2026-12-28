//! Keyboard-side CH582F UART protocol for the AK820 Pro.
//! Times are wrapping millisecond ticks. The caller owns slider debounce,
//! persistence of the selected slot, and keyboard scanning.
#![no_std]
#![forbid(unsafe_code)]

pub mod assets;
pub mod board;
pub mod lcd;
pub mod scan;
mod switches;
pub use switches::Switches;
mod transport;
pub use transport::Link;
mod controls;
mod dispatcher;
pub mod legacy;
mod uart;
pub use controls::{Knob, MUTE, Panel, Platform, Turn};
pub use dispatcher::{Dispatcher, Layers, Output};
pub use keyboard_core::{engine::Report, typing::Timing as TextTiming};
pub use uart::{BAUD, Frame, Transmission};
use uart::{Queue, Receiver};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Slot {
    #[default]
    One = 1,
    Two,
    Three,
}

impl Slot {
    /// Decode the profile byte from the keyboard's saved settings. A
    /// missing, erased, dongle or invalid value selects the first slot.
    pub fn from_profile(profile: u8) -> Self {
        match profile {
            b'2' => Self::Two,
            b'3' => Self::Three,
            _ => Self::One,
        }
    }

    /// Both the persistent byte and the wireless command use ASCII digits.
    pub fn profile(self) -> u8 {
        b'0' + self as u8
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Usb,
    Bluetooth,
    Dongle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Linking,
    Pairing,
    Connected,
    Rejected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub mode: Mode,
    /// Remembered Bluetooth slot, including in USB and dongle modes.
    pub slot: Slot,
    pub state: State,
    pub battery_percent: Option<u8>,
    pub host_leds: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Select(Slot),
    Pair,
    Dongle,
}

/// Values start at the upstream AK820 Pro defaults.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub pair_hold_ms: u32,
    pub retry_ms: u32,
    pub retries: u8,
    pub startup_retry_ms: u32,
    pub pair_retry_ms: u32,
    pub pair_retries: u8,
    pub reselect_ms: u32,
    pub led_confirmation_ms: u32,
    pub battery_poll_ms: u32,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            pair_hold_ms: 1000,
            retry_ms: 10,
            retries: 8,
            startup_retry_ms: 500,
            pair_retry_ms: 400,
            pair_retries: 12,
            reselect_ms: 700,
            led_confirmation_ms: 3000,
            battery_poll_ms: 5000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueError {
    Usb,
    /// The radio is briefly pointed at a different slot. Retry later.
    Switching,
    /// Retry this report before submitting the following one.
    Full,
}

#[derive(Clone, Copy)]
enum Reselect {
    Queued,
    Sent(u32),
}

pub struct Radio {
    pub timing: Timing,
    status: Status,
    tx: Queue,
    rx: Receiver,
    hold: Option<(Button, u32)>,
    pairing: Option<(u32, u8)>,
    reselect: Option<Reselect>,
    linking_since: u32,
    selected_at: u32,
    battery_poll: u32,
    alive: bool,
}

impl Radio {
    pub fn new(remembered: Slot, now: u32) -> Self {
        Self {
            timing: Timing::default(),
            status: Status {
                mode: Mode::Usb,
                slot: remembered,
                state: State::Idle,
                battery_percent: None,
                host_leds: 0,
            },
            tx: Queue::default(),
            rx: Receiver::default(),
            hold: None,
            pairing: None,
            reselect: None,
            linking_since: now,
            selected_at: now,
            battery_poll: now,
            alive: false,
        }
    }

    pub fn status(&self) -> Status {
        self.status
    }

    /// Apply both slider contacts together, after debounce.
    pub fn mode(&mut self, mode: Mode, now: u32) {
        if self.status.mode == mode {
            return;
        }
        self.status.mode = mode;
        self.select(false, now);
    }

    fn profile(&self) -> u8 {
        match self.status.mode {
            Mode::Bluetooth => self.status.slot.profile(),
            Mode::Dongle => b'0',
            Mode::Usb => unreachable!(),
        }
    }

    fn select(&mut self, reselect: bool, now: u32) {
        // Never replay typed data or pairing requests on a new host.
        self.tx = Queue::default();
        self.rx = Receiver::default();
        self.hold = None;
        self.pairing = None;
        self.reselect = reselect.then_some(Reselect::Queued);
        self.status.host_leds = 0;
        if self.status.mode == Mode::Usb {
            self.status.state = State::Idle;
            return;
        }
        self.status.state = State::Linking;
        self.linking_since = now;
        self.selected_at = now;
        let profile = if reselect {
            // While advertising, the module ignores same-slot selects.
            if self.status.slot == Slot::One {
                b'2'
            } else {
                b'1'
            }
        } else {
            self.profile()
        };
        self.tx.push(Frame::control(profile)).unwrap();
    }

    /// Feed debounced edges for the mapped wireless buttons. Selection
    /// happens on press. Only a matching long release requests pairing.
    pub fn button(&mut self, key: Button, down: bool, now: u32) -> Result<(), QueueError> {
        if !down {
            if let Some((held, start)) = self.hold
                && held == key
            {
                if now.wrapping_sub(start) >= self.timing.pair_hold_ms {
                    self.report(Frame::control(0x51))?;
                    self.status.state = State::Pairing;
                    self.status.host_leds = 0;
                    self.pairing = Some((now, self.timing.pair_retries));
                }
                self.hold = None;
            }
            return Ok(());
        }
        match (self.status.mode, key) {
            (Mode::Bluetooth, Button::Select(slot)) => {
                let same = self.status.slot == slot && self.status.state == State::Pairing;
                self.status.slot = slot;
                self.select(same, now);
            }
            (Mode::Dongle, Button::Dongle) => {
                self.select(false, now);
                return Ok(());
            }
            (Mode::Bluetooth | Mode::Dongle, Button::Pair) => {}
            _ => return Ok(()),
        }
        self.hold = Some((key, now));
        Ok(())
    }

    fn report(&mut self, frame: Frame) -> Result<(), QueueError> {
        if self.status.mode == Mode::Usb {
            return Err(QueueError::Usb);
        }
        if self.reselect.is_some() {
            return Err(QueueError::Switching);
        }
        self.tx.push(frame)
    }

    /// The radio accepts boot keyboard reports even during reconnection.
    pub fn keyboard(&mut self, mods: u8, keys: [u8; 6]) -> Result<(), QueueError> {
        let mut report = [mods, 0, 0, 0, 0, 0, 0, 0];
        report[2..].copy_from_slice(&keys);
        self.report(Frame::new(0xa1, &report))
    }

    /// Use zero to release the consumer control.
    pub fn consumer(&mut self, usage: u16) -> Result<(), QueueError> {
        self.report(Frame::new(0xa3, &usage.to_le_bytes()))
    }

    /// Queue a complete pulse for a discrete event such as a knob step.
    /// On backpressure neither edge was queued. Retry the entire tap.
    pub fn consumer_tap(&mut self, usage: u16) -> Result<(), QueueError> {
        if self.tx.remaining() < 2 {
            return Err(QueueError::Full);
        }
        self.consumer(usage)?;
        self.consumer(0)
    }

    /// Pass each UART byte in order. Send a returned acknowledgement
    /// directly, outside the queue, before polling for another transmission.
    #[must_use]
    pub fn receive(&mut self, byte: u8, now: u32) -> Option<[u8; 3]> {
        match self.rx.next(byte)? {
            (0x61, _) => {
                self.alive = true;
                self.tx.ack();
                return None;
            }
            (0x5c, level) if level <= 100 => self.status.battery_percent = Some(level),
            (0x5b, code) if self.status.mode != Mode::Usb && self.reselect.is_none() => {
                let state = match code {
                    0x31 => State::Pairing,
                    0x32 => State::Connected,
                    0x33 | 0x34 => State::Linking,
                    0x36 => State::Rejected,
                    _ => return Some(uart::ACK),
                };
                if state != State::Connected {
                    self.status.host_leds = 0;
                }
                if state == State::Linking {
                    self.linking_since = now;
                }
                if matches!(state, State::Connected | State::Pairing) {
                    self.pairing = None;
                }
                self.status.state = state;
            }
            (0x5a, leds) => {
                if leds <= 0x1f && self.reselect.is_none() {
                    if self.status.state == State::Linking
                        && now.wrapping_sub(self.linking_since) >= self.timing.led_confirmation_ms
                    {
                        self.status.state = State::Connected;
                        self.pairing = None;
                    }
                    if self.status.state == State::Connected {
                        self.status.host_leds = leds;
                    }
                }
                return None;
            }
            _ => {}
        }
        Some(uart::ACK)
    }

    fn schedule(&mut self, now: u32) {
        if self.status.mode != Mode::Usb {
            if let Some(reselect) = self.reselect {
                if let Reselect::Sent(start) = reselect
                    && now.wrapping_sub(start) >= self.timing.reselect_ms
                {
                    let hold = self.hold;
                    self.select(false, now);
                    self.hold = hold;
                }
                return;
            }
            if !self.alive
                && now.wrapping_sub(self.selected_at) >= self.timing.startup_retry_ms
                && self.tx.push(Frame::control(self.profile())).is_ok()
            {
                self.selected_at = now;
            }
            if let Some((start, remaining)) = self.pairing
                && remaining > 0
                && now.wrapping_sub(start) >= self.timing.pair_retry_ms
                && self.tx.push(Frame::control(0x51)).is_ok()
            {
                self.pairing = Some((now, remaining - 1));
            }
        }
        if now.wrapping_sub(self.battery_poll) >= self.timing.battery_poll_ms
            && self.tx.push(Frame::control(0x53)).is_ok()
        {
            self.battery_poll = now;
        }
    }

    /// Offer at most one whole frame. Return true from the callback
    /// only when the UART accepted every byte, false if it accepted none.
    pub fn poll(&mut self, now: u32, send: impl FnOnce(&[u8]) -> bool) -> Transmission {
        self.schedule(now);
        let result = self.tx.poll(now, self.timing, send);
        // The temporary profile is the only frame allowed while reselecting.
        // Start its dwell time on the first successful send. Retries keep that timestamp.
        if matches!(self.reselect, Some(Reselect::Queued)) && result == Transmission::Sent {
            self.reselect = Some(Reselect::Sent(now));
        }
        result
    }
}

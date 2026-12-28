//! One ordered input queue for the wired endpoint and both radio transports.
use crate::{
    Button, Knob, MUTE, Mode, Panel, QueueError, Radio, Report, Slot, State, Status, TextTiming,
    Timing, Transmission,
};
use crate::{Platform, board, legacy};
use keyboard_core::typing::Typing;

#[derive(Clone, Copy, Debug, Default)]
pub struct Layers {
    pub function: bool,
    /// The caller resolves the Swedish enable and plain Right Alt preferences.
    pub swedish: bool,
    pub shift: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Keyboard([u8; 8]),
    Consumer(u16),
}

#[derive(Clone, Copy)]
enum Input {
    Keyboard(Report),
    Consumer(u16),
    Text(char),
}

#[derive(Default)]
struct Sent {
    keyboard: [u8; 8],
    consumer: u16,
}

impl Sent {
    fn offer(&mut self, out: Output, send: impl FnOnce(Output) -> bool) -> bool {
        match out {
            Output::Keyboard(k) if k == self.keyboard => return true,
            Output::Consumer(c) if c == self.consumer => return true,
            _ => {}
        }
        if !send(out) {
            return false;
        }
        match out {
            Output::Keyboard(k) => self.keyboard = k,
            Output::Consumer(c) => self.consumer = c,
        }
        true
    }
}

const CAPACITY: usize = 32;
const PLAY_PAUSE: u16 = 0xcd;
const NEXT_TRACK: u16 = 0xb5;
const DEFAULT_WINDOW: u8 = 30;

/// Feed events in scan order. On Full retry the same event before accepting
/// another input. Mode changes always take priority over a backed-up queue.
pub struct Dispatcher {
    pub(crate) map: &'static board::Map,
    radio: Radio,
    panel: Panel,
    knob: Knob,
    inputs: [Input; CAPACITY],
    head: usize,
    len: usize,
    held: Report,
    blocked: Report,
    physical: Report,
    sent: Sent,
    retry_release: Option<Output>,
    typing: Typing,
    // Preserve ownership of a shortcut through Fn release or a host change.
    consumed: [u16; 6],
    muted: bool,
    play_press: Option<u32>,
    window_10ms: u8,
    switching: bool,
    selection: Option<(Button, u32)>,
    release: Option<(Button, u32)>,
}

impl Dispatcher {
    pub fn new(panel: Panel, knob: Knob, saved: Slot, timing: TextTiming, now: u32) -> Self {
        Self::with_keymap(&board::DEFAULT, panel, knob, saved, timing, now)
    }

    pub fn with_keymap(
        map: &'static board::Map,
        panel: Panel,
        knob: Knob,
        saved: Slot,
        timing: TextTiming,
        now: u32,
    ) -> Self {
        let mut radio = Radio::new(saved, now);
        radio.mode(panel.mode, now);
        Self {
            map,
            radio,
            panel,
            knob,
            inputs: [Input::Consumer(0); CAPACITY],
            head: 0,
            len: 0,
            held: Report::default(),
            blocked: Report::default(),
            physical: Report::default(),
            sent: Sent::default(),
            retry_release: None,
            typing: Typing::new(timing),
            consumed: [0; 6],
            muted: false,
            play_press: None,
            window_10ms: DEFAULT_WINDOW,
            switching: false,
            selection: None,
            release: None,
        }
    }

    pub fn timing(&mut self) -> &mut Timing {
        &mut self.radio.timing
    }

    /// VIA id_isycat_td_term is expressed in units of ten milliseconds.
    pub fn set_play_next_window(&mut self, units: u8) -> bool {
        if !(10..=100).contains(&units) {
            return false;
        }
        self.window_10ms = units;
        true
    }

    pub fn play_next_window(&self) -> u8 {
        self.window_10ms
    }
    pub fn status(&self) -> Status {
        self.radio.status()
    }
    pub fn panel(&self) -> Panel {
        self.panel
    }

    #[must_use]
    pub fn receive(&mut self, byte: u8, now: u32) -> Option<[u8; 3]> {
        self.radio.receive(byte, now)
    }

    pub(crate) fn line_error(&mut self) {
        self.radio.rx = Default::default();
    }

    pub fn set_panel(&mut self, panel: Panel) {
        if self.panel.mode != panel.mode {
            self.switch(None);
        }
        self.panel = panel;
    }

    /// Only call after a real USB detach or reset. A host that's gone
    /// cannot take a release. A busy endpoint must instead be retried.
    pub fn usb_detached(&mut self) {
        if self.radio.status.mode == Mode::Usb {
            self.sent = Sent::default();
            if !self.switching {
                self.switch(None);
            }
        }
    }

    fn switch(&mut self, selection: Option<(Button, u32)>) {
        self.switching = true;
        self.selection = selection;
        self.release = None;
        self.radio.tx.discard_unsent();
        self.radio.hold = None;
        self.radio.pairing = None;
        self.len = 0;
        self.typing = Typing::new(self.typing.timing);
        self.physical = Report::default();
        self.blocked = self.held;
        self.muted = false;
        self.play_press = None;
    }

    // Reserve room on the first press, including the eventual release.
    // Other input may continue while the second tap is undecided.
    fn available(&self) -> usize {
        CAPACITY - self.len - 2 * usize::from(self.play_press.is_some())
    }

    fn expire_play(&mut self, now: u32) {
        if self
            .play_press
            .is_some_and(|start| now.wrapping_sub(start) >= u32::from(self.window_10ms) * 10)
        {
            self.play_press = None;
            self.tap(PLAY_PAUSE).expect("reserved consumer pulse");
        }
    }

    fn play_next(&mut self, now: u32) -> Result<(), QueueError> {
        self.expire_play(now);
        if self.play_press.take().is_some() {
            return self.tap(NEXT_TRACK);
        }
        if self.available() < 2 {
            return Err(QueueError::Full);
        }
        self.play_press = Some(now);
        Ok(())
    }

    fn push(&mut self, event: Input) -> Result<(), QueueError> {
        if self.available() == 0 {
            return Err(QueueError::Full);
        }
        self.inputs[(self.head + self.len) % CAPACITY] = event;
        self.len += 1;
        Ok(())
    }

    fn consumer(&self) -> u16 {
        if self.muted {
            MUTE
        } else if self.blocked.consumer == 0 {
            self.held.consumer
        } else {
            0
        }
    }

    /// Supply the complete mapped report excluding consumed shortcuts.
    /// A snapshot occupies one queue position even if both endpoints change.
    pub fn report(&mut self, report: Report) -> Result<(), QueueError> {
        if report == self.held {
            return Ok(());
        }
        let mut blocked = self.blocked;
        blocked.mods &= report.mods;
        if blocked.consumer != report.consumer {
            blocked.consumer = 0;
        }
        let mut next = report;
        next.mods &= !blocked.mods;
        for (old, key) in blocked.keys.iter_mut().zip(&mut next.keys) {
            *old &= *key;
            *key &= !*old;
        }
        if self.muted {
            next.consumer = MUTE;
        } else if blocked.consumer != 0 {
            next.consumer = 0;
        }
        self.push(Input::Keyboard(next))?;
        self.held = report;
        self.blocked = blocked;
        Ok(())
    }

    /// Queue the whole pulse, restoring a held consumer key on the second edge.
    pub fn tap(&mut self, usage: u16) -> Result<(), QueueError> {
        if self.available() < 2 {
            return Err(QueueError::Full);
        }
        self.push(Input::Consumer(usage))?;
        self.push(Input::Consumer(self.consumer()))
    }

    pub fn knob(&mut self, b2: bool, a10: bool) -> Result<(), QueueError> {
        let mut knob = self.knob;
        if let Some(turn) = knob.sample(b2, a10) {
            self.tap(turn.default_usage())?;
        }
        self.knob = knob;
        Ok(())
    }

    pub fn text(&mut self, ch: char) -> Result<(), QueueError> {
        self.push(Input::Text(ch))
    }

    /// Matrix defaults from the AK820 Pro layout. Return false for the
    /// active keymap to handle. Repeat samples of a consumed press are inert.
    pub fn shortcut(
        &mut self,
        row: u8,
        col: u8,
        down: bool,
        layers: Layers,
        now: u32,
    ) -> Result<bool, QueueError> {
        if usize::from(row) >= board::ROWS || usize::from(col) >= board::COLS {
            return Ok(false);
        }
        let mask = 1 << col;
        let row_index = row as usize;
        let held = self.consumed[row_index] & mask != 0;
        if held == down {
            return Ok(held);
        }
        let index = row_index * board::COLS + usize::from(col);
        let (base, function) = match self.panel.platform {
            Platform::Windows => (0, 2),
            Platform::Mac => (3, 4),
        };
        let button = match self.map.keys[function][index].code {
            legacy::BT1 => Some(Button::Select(Slot::One)),
            legacy::BT2 => Some(Button::Select(Slot::Two)),
            legacy::BT3 => Some(Button::Select(Slot::Three)),
            legacy::DONGLE => Some(Button::Dongle),
            legacy::PAIR => Some(Button::Pair),
            _ => None,
        };
        if (row, col) == board::KNOB {
            let layer = if layers.function { function } else { base };
            let code = self.map.keys[layer][index].code;
            if down && code == legacy::PLAY_NEXT {
                self.play_next(now)?;
            } else if down && code != 0xa8 {
                return Ok(false);
            } else if down || self.muted {
                let prior = self.muted;
                self.muted = down;
                if let Err(e) = self.push(Input::Consumer(self.consumer())) {
                    self.muted = prior;
                    return Err(e);
                }
            }
        } else if let Some(button) = button
            && (layers.function || !down)
        {
            match (down, self.panel.mode, button) {
                (true, Mode::Bluetooth, Button::Select(_))
                | (true, Mode::Dongle, Button::Dongle) => self.switch(Some((button, now))),
                (true, Mode::Bluetooth | Mode::Dongle, Button::Pair) => {
                    if self.switching {
                        return Err(QueueError::Switching);
                    }
                    self.radio.button(button, true, now)?;
                }
                (false, _, _) if self.selection.is_some_and(|(key, _)| key == button) => {
                    self.release = Some((button, now));
                }
                (false, _, _) => self.radio.button(button, false, now)?,
                _ => {}
            }
        } else if down {
            if !layers.swedish {
                return Ok(false);
            }
            let Some(text) = self.map.keys[1][index].text(layers.shift) else {
                return Ok(false);
            };
            if text.chars().count() > self.available() {
                return Err(QueueError::Full);
            }
            for ch in text.chars() {
                self.text(ch)?;
            }
        }
        self.consumed[row_index] ^= mask;
        Ok(true)
    }

    fn next(&mut self, now: u32, locks: u8, mut usb: impl FnMut(Output) -> bool) {
        if !self.radio.tx.empty() && self.radio.status.mode != Mode::Usb {
            return;
        }
        let radio = &mut self.radio;
        let sent = &mut self.sent;
        let status = radio.status;
        let mut send = |out| {
            if radio.status.mode == Mode::Usb {
                return usb(out);
            }
            match out {
                Output::Keyboard(bytes) => radio.keyboard(bytes[0], bytes[2..].try_into().unwrap()),
                Output::Consumer(usage) => radio.consumer(usage),
            }
            .is_ok()
        };
        if let Some(release) = self.retry_release {
            if (self.switching || status.state == State::Connected) && send(release) {
                self.retry_release = None;
            }
            return;
        }
        if self.switching {
            if sent.keyboard != [0; 8] {
                sent.offer(Output::Keyboard([0; 8]), send);
                return;
            }
            if sent.consumer != 0 {
                sent.offer(Output::Consumer(0), send);
                return;
            }
            // The slider can leave and return between two polls, after
            // the unsent selection for this profile has been discarded.
            if self.selection.is_none() && status.mode == self.panel.mode {
                radio.select(false, now);
            } else {
                radio.mode(self.panel.mode, now);
            }
            if let Some((button, start)) = self.selection.take() {
                radio.button(button, true, start).unwrap();
            }
            self.switching = false;
            return;
        }
        if let Some((button, end)) = self.release {
            if radio.button(button, false, end).is_ok() {
                self.release = None;
            }
            return;
        }
        let locks = match status.mode {
            Mode::Usb => locks,
            _ if status.state == State::Connected => status.host_leds,
            _ => return,
        };
        if !self.typing.busy() && self.len > 0 {
            match self.inputs[self.head] {
                Input::Keyboard(r) => {
                    let keys = r.boot_after(sent.keyboard);
                    if keys != sent.keyboard {
                        sent.offer(Output::Keyboard(keys), send);
                        return;
                    }
                    if !sent.offer(Output::Consumer(r.consumer), send) {
                        return;
                    }
                    self.physical = r;
                }
                Input::Consumer(usage) => {
                    if !sent.offer(Output::Consumer(usage), send) {
                        return;
                    }
                }
                Input::Text(ch) => self.typing.start(ch.encode_utf8(&mut [0; 4])),
            }
            self.head = (self.head + 1) % CAPACITY;
            self.len -= 1;
            return;
        }
        self.typing.poll(now, locks, self.physical, |r| {
            sent.offer(Output::Keyboard(r.boot_after(sent.keyboard)), &mut send)
        });
    }

    /// USB accepts a whole report or returns false. UART uses Radio::poll's
    /// contract. Report expiration to the caller even on an old-host release.
    pub fn poll(
        &mut self,
        now: u32,
        usb_locks: u8,
        usb: impl FnMut(Output) -> bool,
        uart: impl FnOnce(&[u8]) -> bool,
    ) -> Transmission {
        self.expire_play(now);
        self.next(now, usb_locks, usb);
        let result = self.radio.poll(now, uart);
        // A release can be the last event for hours. Don't rely on a
        // subsequent keystroke to clear a possible stuck key. Handovers
        // still finish after the old transport's bounded retry window.
        if let Transmission::Expired(frame) = result
            && !self.switching
        {
            self.retry_release = match frame.bytes()[0] {
                0xa1 if self.sent.keyboard == [0; 8] => Some(Output::Keyboard([0; 8])),
                0xa3 if self.sent.consumer == 0 => Some(Output::Consumer(0)),
                _ => self.retry_release,
            };
        }
        result
    }
}

//! Transport-independent scanner and report queue for the ANSI board.
use crate::{COLS, DEFAULT, Knob, Map, ROWS, input::Inputs};
use keyboard_core::engine::{Engine, Event, Report, Settings};
use stm32f303::Io;

#[cfg(feature = "via")]
#[path = "storage.rs"]
pub mod storage;

const CELLS: usize = ROWS * COLS;

/// Neutral keymap defaults. Applications can supply their own remap rules,
/// layer behavior and timing to [Keyboard::new].
pub const SETTINGS: Settings = Settings {
    debounce: 5,
    altgr_enabled: true,
    plain_ralt: true,
    altgr_extra: true,
    tap_ralt: true,
    extra_keys: &[],
    hold_ms: 200,
    interrupt_hold: true,
    dance_ms: 200,
    dance: [0; 2],
    tap_hold: [(0, 0); 4],
    rules: &[],
    groups: 0,
    mask: 0x71,
    hide: false,
    add_first: false,
};

/// The first two variants are complete reports for separate HID interfaces.
/// A board action is a local notification. This driver never resets the MCU.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Output {
    Keyboard([u8; 8]),
    Consumer([u8; 2]),
    Action(u16),
    Text { slot: u8, shifted: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Poll {
    Idle,
    Waiting,
    Blocked,
    Sent,
}

/// Service pending output before attempting another scan. No row or
/// encoder contact has been sampled when this is returned.
#[derive(Debug, PartialEq, Eq)]
pub struct Backpressure;

#[derive(Clone, Copy)]
enum Item {
    Send(Output),
    Delay,
}

// Keep scanning through short endpoint stalls. Before each scan reserve
// enough space for every cell to change. A normal edge may refresh both
// interfaces, a modifier and an action. AltGr fallback may also refresh
// modifiers. One navigation rule can enter suppression per scan. Reserve
// extra space for its mask, a lone AltGr tap and a full encoder chord.
const BACKLOG: usize = 32;
const CAPACITY: usize = BACKLOG + 6 * CELLS + 24;
struct Queue {
    items: [Item; CAPACITY],
    head: usize,
    len: usize,
    // Tail state includes all pending packets, even if the host is busy.
    keyboard: [u8; 8],
    consumer: u16,
    sent_ms: u32,
}
impl Queue {
    fn push(&mut self, item: Item) {
        assert!(
            self.len < CAPACITY,
            "scan exceeded reserved output capacity"
        );
        self.items[(self.head + self.len) % CAPACITY] = item;
        self.len += 1;
    }

    fn pop(&mut self) {
        self.head = (self.head + 1) % CAPACITY;
        self.len -= 1;
    }

    fn report(&mut self, report: Report) {
        let keys = report.boot_after(self.keyboard);
        if self.keyboard != keys {
            self.push(Item::Send(Output::Keyboard(keys)));
            self.keyboard = keys;
        }
        if self.consumer != report.consumer {
            self.consumer = report.consumer;
            self.push(Item::Send(Output::Consumer(report.consumer.to_le_bytes())));
        }
    }

    fn enqueue(&mut self, event: Event) {
        match event {
            Event::Hid(r) => self.report(r),
            Event::TapDelay => self.push(Item::Delay),
            Event::Action(code) => self.push(Item::Send(Output::Action(code))),
            Event::Text(slot, shifted) => self.push(Item::Send(Output::Text {
                slot: slot.try_into().expect("keyboard-core text slot"),
                shifted,
            })),
        }
    }

    fn turn(&mut self, held: Report, code: u16) {
        let mut tap = held;
        tap.add(code);
        if tap == held {
            return;
        }
        // Establish a chord's modifiers first and release them last.
        let modified = Report {
            mods: tap.mods,
            ..held
        };
        self.report(modified);
        self.report(tap);
        self.push(Item::Delay);
        self.report(modified);
        self.report(held);
    }
}

pub struct Keyboard {
    map: Map,
    knob: Knob,
    engine: Engine<CELLS>,
    queue: Queue,
    tap_ms: u32,
    #[cfg(feature = "via")]
    pending_save: bool,
}
// Limit the runtime's resident state separately from transport and stack.
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<Keyboard>() <= 16 * 1024);
impl Default for Keyboard {
    fn default() -> Self {
        Self::new(SETTINGS, 5)
    }
}
impl Keyboard {
    pub fn new(settings: Settings, tap_ms: u32) -> Self {
        Self {
            map: DEFAULT,
            knob: Knob::default(),
            engine: Engine::new(settings),
            tap_ms,
            #[cfg(feature = "via")]
            pending_save: false,
            queue: Queue {
                items: [Item::Delay; CAPACITY],
                head: 0,
                len: 0,
                keyboard: [0; 8],
                consumer: 0,
                sent_ms: 0,
            },
        }
    }
    pub fn layer(&self) -> usize {
        self.engine.layer
    }

    pub fn set_parent(&mut self, layer: usize, parent: usize) -> bool {
        let accepted = self.map.set_parent(layer, parent);
        #[cfg(feature = "via")]
        if accepted {
            self.pending_save = true;
        }
        accepted
    }

    /// Cancel pending taps, reports and partial gestures before changing
    /// hosts. Keep the live map, including VIA edits.
    pub fn disconnect<P: Io>(&mut self, inputs: &mut Inputs<P>) {
        inputs.reset_rotation();
        self.engine = Engine::new(self.engine.settings);
        self.queue.head = 0;
        self.queue.len = 0;
        self.queue.keyboard = [0; 8];
        self.queue.consumer = 0;
        self.queue.sent_ms = 0;
    }

    /// Sample a full matrix, then sample the knob on the resulting layer.
    /// Read wrapping (milliseconds, microseconds) after scanning the rows.
    pub fn scan<P: Io>(
        &mut self,
        inputs: &mut Inputs<P>,
        delay_us: impl FnMut(u16),
        clock: impl FnOnce() -> (u32, u32),
    ) -> Result<(), Backpressure> {
        if self.queue.len > BACKLOG {
            return Err(Backpressure);
        }
        let rows = inputs.scan(delay_us);
        let (ms, us) = clock();
        self.engine
            .scan_micros(&self.map, &rows, COLS, ms, us, |event| {
                self.queue.enqueue(event)
            });
        if let Some(code) = inputs.rotation(&self.knob, &self.map, self.layer()) {
            self.queue.turn(self.engine.report(), code);
        }
        Ok(())
    }

    /// Offer at most one packet or action. Return true from the callback
    /// only once accepted. A blocked packet stays at the head unchanged.
    pub fn poll(&mut self, now_ms: u32, send: impl FnOnce(Output) -> bool) -> Poll {
        let q = &mut self.queue;
        while q.len != 0 {
            match q.items[q.head] {
                Item::Send(output) => {
                    if !send(output) {
                        return Poll::Blocked;
                    }
                    if matches!(output, Output::Keyboard(_) | Output::Consumer(_)) {
                        q.sent_ms = now_ms;
                    }
                    q.pop();
                    return Poll::Sent;
                }
                Item::Delay => {
                    if now_ms.wrapping_sub(q.sent_ms) < self.tap_ms {
                        return Poll::Waiting;
                    }
                    q.pop();
                }
            }
        }
        Poll::Idle
    }

    #[cfg(feature = "via")]
    pub fn via(&mut self, packet: &mut [u8; 32]) {
        if !self.valid_write(packet) {
            packet[0] = 0xff;
            return;
        }
        self.knob.via(&mut self.map, packet);
        if matches!(packet[0], 5 | 6 | 0x13 | 0x15) {
            self.pending_save = true;
        }
    }

    #[cfg(feature = "via")]
    fn valid_write(&self, p: &[u8; 32]) -> bool {
        match p[0] {
            5 => valid_key(u16::from_be_bytes([p[4], p[5]])),
            0x15 => valid_tap(u16::from_be_bytes([p[4], p[5]])),
            0x13 => {
                // Validate the final big-endian words before changing any
                // byte, including unaligned VIA writes crossing a key.
                let start = usize::from(u16::from_be_bytes([p[1], p[2]]));
                let len = usize::from(p[3]);
                let end = start + len;
                if len > 28 || end > self.map.layers.len() * CELLS * 2 {
                    return false;
                }
                for i in start / 2..end.div_ceil(2) {
                    let mut bytes = self.map.keys[i / CELLS][i % CELLS].code.to_be_bytes();
                    for (n, byte) in bytes.iter_mut().enumerate() {
                        let at = 2 * i + n;
                        if (start..end).contains(&at) {
                            *byte = p[4 + (at - start)];
                        }
                    }
                    if !valid_key(u16::from_be_bytes(bytes)) {
                        return false;
                    }
                }
                true
            }
            _ => true,
        }
    }
}

#[cfg(feature = "via")]
fn valid_tap(code: u16) -> bool {
    matches!(code, 0 | 1) || code <= 0x1fff && matches!(code as u8,4..=0xa4|0xa8..=0xae|0xe0..=0xe7)
}

#[cfg(feature = "via")]
fn valid_key(code: u16) -> bool {
    valid_tap(code)
        || code == 0x7c00
        || (matches!(code,0x5200..=0x523f|0x5260..=0x527f)
            && usize::from(code & 31) < crate::ENCODER.len())
}

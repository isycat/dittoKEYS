//! Personal scan, typing and lighting paths shared by both MCU targets.
use crate::{COLS, Keyboard, ROWS, TIMING, keyboard, lighting::Lighting, text};
use gmmk_pro::{
    Board,
    runtime::{Backpressure, Controls, Output, Poll},
};
use keyboard_core::{engine::Report, lighting::Hit, typing::Typing};

pub struct Session<B: Board<3>, const DASH: bool = false> {
    pub keyboard: Keyboard<B, DASH>,
    pub lights: Lighting,
    pub hit: Option<Hit>,
    pub nkro: bool,
    typing: Typing,
    held: Report,
    rows: [u32; ROWS],
    suppressed: [u32; ROWS],
    rollover: Option<Report>,
}

impl<B: Board<3>, const DASH: bool> Default for Session<B, DASH> {
    #[inline(always)]
    fn default() -> Self {
        Self {
            keyboard: keyboard(),
            lights: Lighting::default(),
            hit: None,
            nkro: false,
            typing: Typing::new(TIMING),
            held: Report::default(),
            rows: [0; ROWS],
            suppressed: [0; ROWS],
            rollover: None,
        }
    }
}

struct Sample<'a, T> {
    inputs: &'a mut T,
    rows: [u32; ROWS],
    paint: bool,
}
impl<T: Controls> Controls for Sample<'_, T> {
    fn scan(&mut self, _: impl FnMut(u16)) -> [u32; ROWS] {
        self.rows
    }
    fn reset_rotation(&mut self) {
        self.inputs.reset_rotation()
    }
    fn detent(&mut self) -> Option<bool> {
        self.inputs.detent().filter(|_| !self.paint)
    }
}

impl<B: Board<3>, const DASH: bool> Session<B, DASH> {
    pub fn disconnect(&mut self, inputs: &mut impl Controls) {
        self.keyboard.disconnect(inputs);
        self.typing = Typing::new(TIMING);
        self.lights.painting_since = None;
        self.rows.fill(0);
        self.suppressed.fill(0);
        self.hit = None;
        self.held = Report::default();
        self.rollover = None;
    }

    pub fn scan(
        &mut self,
        inputs: &mut impl Controls,
        delay_us: impl FnMut(u16),
        clock: impl FnOnce() -> (u32, u32),
        leds: &[aw20216s::Led],
    ) -> Result<(), Backpressure> {
        // A 6KRO overflow report only records the rollover flag. Keep the
        // matching full bitmap until the host has consumed this sample.
        if self.rollover.is_some() {
            return Err(Backpressure);
        }
        let mut rows = inputs.scan(delay_us);
        let (ms, us) = clock();
        let paint = self.lights.painting(ms);
        for (row, bits) in rows.iter_mut().enumerate() {
            let mut rising = *bits & !self.rows[row];
            self.rows[row] = *bits;
            while rising != 0 {
                let i = row * COLS + rising.trailing_zeros() as usize;
                rising &= rising - 1;
                if let Some(led) = leds.iter().find(|led| led.key == Some(i)) {
                    let [x, y] = led.pixel;
                    self.hit = Some(Hit { at: ms, x, y });
                    if paint {
                        self.lights.paint[i] = self.lights.brush;
                        self.lights.painting_since = Some(ms);
                    }
                }
            }
            // Don't type a held paint key when leaving paint mode.
            if paint {
                self.suppressed[row] = *bits;
            } else {
                self.suppressed[row] &= *bits;
            }
            *bits &= !self.suppressed[row];
        }
        self.keyboard.scan(
            &mut Sample {
                inputs,
                rows,
                paint,
            },
            |_| {},
            || (ms, us),
        )?;
        let report = self.keyboard.report();
        if report.boot()[2] == 1 && report != self.held {
            self.rollover = Some(report);
        }
        Ok(())
    }

    /// Send reports with endpoint backpressure. Returns true only for the
    /// explicit bootloader binding. The USB owner chooses boot vs bitmap.
    pub fn poll(
        &mut self,
        ms: u32,
        locks: u8,
        mut send: impl FnMut(Report, bool) -> bool,
        mut consumer: impl FnMut([u8; 2]) -> bool,
    ) -> bool {
        // Finish a text sequence before consuming later physical events.
        // Poll while idle as well so a borrowed Num Lock can be restored.
        self.typing
            .poll(ms, locks, self.held, |r| send(r, self.nkro));
        if self.typing.busy() {
            return false;
        }
        loop {
            let mut boot = false;
            let result = self.keyboard.poll(ms, |out| match out {
                Output::Keyboard(k) => {
                    let r = if k[2] == 1 {
                        self.rollover.unwrap_or(self.held)
                    } else {
                        let mut r = Report {
                            mods: k[0],
                            ..Report::default()
                        };
                        for &key in &k[2..] {
                            r.add(u16::from(key));
                        }
                        r
                    };
                    if !send(r, self.nkro) {
                        return false;
                    }
                    self.held = r;
                    true
                }
                Output::Consumer(c) => consumer(c),
                Output::Text { slot, shifted } => {
                    if let Some(s) = text(usize::from(slot), shifted) {
                        if !send(
                            Report {
                                mods: 0,
                                ..self.held
                            },
                            self.nkro,
                        ) {
                            return false;
                        }
                        self.typing.start_after_release(s);
                    }
                    true
                }
                Output::Action(code) => {
                    match code {
                        0x7c00 => boot = true,
                        0x7013 => {
                            if !send(self.held, !self.nkro) {
                                return false;
                            }
                            self.nkro = !self.nkro;
                        }
                        _ => self.lights.action(code),
                    }
                    true
                }
            });
            if boot || self.typing.busy() {
                return boot;
            }
            if result == Poll::Idle
                && let Some(r) = self.rollover
            {
                // Every change beyond six simultaneous keys looks identical
                // to the boot report queue. Deliver these changes explicitly.
                if r == self.held || send(r, self.nkro) {
                    self.held = r;
                    self.rollover = None;
                }
            }
            if result != Poll::Sent {
                return false;
            }
        }
    }
}

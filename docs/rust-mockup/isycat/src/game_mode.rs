//! Game mode.
//!
//! With "Follow the PC's Num Lock" on (the default), game mode IS the host's
//! Num Lock state: a helper on the PC flips Num Lock when a game goes
//! fullscreen, and Fn+G just toggles Num Lock. The CTRL has no numpad, so Num
//! Lock is otherwise unused, except that core briefly borrows it to type Alt
//! codes (å ä ö — ¿ ¡). Those borrows are ignored here.
//!
//! In game mode: F1 is plain F1 (outside it sends the configured key, by
//! default Alt+F23), F1 lights up, and optionally the nav remaps and the AltGr
//! layer switch off.

use crate::settings;
use drop_ctrl_v1::leds;
use keyboard_core::hid::HostLeds;
use keyboard_core::keycode::Key;
use keyboard_core::led::Hsv;
use keyboard_core::{Behaviour, CustomKey, Ctx, Flow, KeyEvent};

#[derive(Default)]
pub struct GameMode {
    active: bool,
    f1_sent: Option<Key>, // what the current F1 press registered
}

impl Behaviour for GameMode {
    fn on_key(&mut self, cx: &mut Ctx, ev: &KeyEvent) -> Flow { self.f1(cx, ev) }
    fn on_custom(&mut self, cx: &mut Ctx, key: CustomKey, pressed: bool) {
        if pressed && crate::CustomKey::from(key) == crate::CustomKey::GameToggle { self.toggle(cx); }
    }
    fn on_host_leds(&mut self, cx: &mut Ctx, leds: HostLeds) { self.follow(cx, leds) }
    fn tick(&mut self, cx: &mut Ctx) { self.poll(cx) }
    fn render(&mut self, cx: &mut Ctx, frame: &mut keyboard_core::lighting::Frame) { self.light(cx, frame) }
}

impl GameMode {
    fn toggle(&mut self, cx: &mut Ctx) {
        let s = settings::game(cx);
        if !s.follow_num_lock() {
            return self.set(cx, !self.active);
        }
        if cx.num_lock_borrowed() {
            // Num Lock is only on because of an Alt code and the real state is
            // off. Keep it on instead of toggling: that turns game mode on.
            cx.adopt_borrowed_num_lock();
        } else {
            cx.tap(Key::NUM_LOCK);
        }
    }

    fn follow(&mut self, cx: &mut Ctx, leds: HostLeds) {
        if settings::game(cx).follow_num_lock() && !cx.num_lock_borrowed() && leds.num_lock != self.active {
            self.set(cx, leds.num_lock);
        }
    }

    /// A borrow can end without a new LED report, so re-check now and then.
    fn poll(&mut self, cx: &mut Ctx) {
        let leds = cx.host_leds();
        self.follow(cx, leds);
        // The app can switch game mode too (live setting, not saved).
        if let Some(want) = settings::game(cx).take_active_request() {
            if want != self.active { self.toggle(cx); }
        }
    }

    fn f1(&mut self, cx: &mut Ctx, ev: &KeyEvent) -> Flow {
        if ev.key != Key::F1 { return Flow::Pass; }
        let s = settings::game(cx);
        match (ev.pressed, self.f1_sent) {
            (true, _) if s.f1_swap() && !self.active && s.f1_target() != Key::NONE => {
                let k = s.f1_target();
                cx.press(k);
                self.f1_sent = Some(k);
                Flow::Handled
            }
            (false, Some(k)) => {
                cx.release(k);
                self.f1_sent = None;
                Flow::Handled
            }
            _ => Flow::Pass,
        }
    }

    fn light(&mut self, cx: &mut Ctx, frame: &mut keyboard_core::lighting::Frame) {
        let s = settings::game(cx);
        if self.active && s.led() {
            let c = s.led_colour();
            frame.set_hsv(leds::F1, Hsv { h: c.h, s: c.s, v: s.led_brightness() });
        }
    }

    fn set(&mut self, cx: &mut Ctx, on: bool) {
        self.active = on;
        let bypass = on && settings::game(cx).bypass();
        cx.set_feature_bypass("remaps", bypass);
        cx.set_layer_disabled("altgr", bypass);     // Right Alt is then a plain Right Alt
        settings::game(cx).set_active_live(on);
        cx.notify(settings::game::ACTIVE);
    }
}

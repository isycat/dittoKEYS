use isycat::{
    COLS, Config,
    board::{
        hardware::{self},
        mcu::{cortex_m::peripheral::DWT, hid::*, usb_device::prelude::*},
    },
    protocol::{Session, Status},
};
use keyboard_core::engine::{Engine, Event, Report};

// Preserve the board's LED order when several switches close together.
// Empty matrix positions must never trigger paint or reactive lighting.
const KEY_LED: [u8; 88] = {
    let mut map = [u8::MAX; 88];
    let mut i = 0;
    while i < isycat::LEDS.len() {
        if let Some(key) = isycat::LEDS[i].key {
            map[key] = i as u8;
        }
        i += 1;
    }
    map
};

#[inline(never)]
fn restore(storage: &isycat::board::mcu::storage::Storage, live: &mut Config) -> bool {
    let mut bytes = [0; isycat::persistence::CAPACITY];
    match storage.load(&mut bytes) {
        Ok(None) => isycat::defaults::initialize(live),
        Ok(Some(n)) => isycat::persistence::restore(live, &bytes[..n]),
        // Never replace a snapshot from a different schema on a key press.
        _ => false,
    }
}

/// Stable across firmware updates and USB resets. FNV-1a over the full chip
/// number gives the host a board identifier without exposing the raw words.
#[cfg(feature = "native")]
fn usb_serial() -> [u8; 16] {
    let chip = isycat::board::mcu::hal::serial_number();
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in b"dittoKEYS-CTRL".iter().chain(&chip) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
    }
    let mut serial = [0; 16];
    for digit in serial.iter_mut().rev() {
        *digit = b"0123456789ABCDEF"[(hash & 15) as usize];
        hash >>= 4;
    }
    serial
}

#[cortex_m_rt::entry]
fn main() -> ! {
    let mut hw = hardware::init();
    #[cfg(feature = "native")]
    let serial = usb_serial();
    let strings = StringDescriptors::default()
        .manufacturer(hardware::MAKER)
        .product(hardware::PRODUCT);
    #[cfg(feature = "native")]
    let strings = strings.serial_number(core::str::from_utf8(&serial).unwrap());
    let bus = &hw.bus;
    let mut keyboard = Hid::new(bus, KEYBOARD, 8);

    let mut raw = Hid::new(bus, RAW, 32);
    let mut consumer = Hid::new(bus, CONSUMER, 2);
    let mut nkro = Hid::new(bus, NKRO, 29);
    let mut device = UsbDeviceBuilder::new(bus, UsbVidPid(isycat::board::VID, isycat::board::PID))
        .strings(&[strings])
        .unwrap()
        .device_release(isycat::board::RELEASE)
        .supports_remote_wakeup(true)
        .max_packet_size_0(64)
        .unwrap()
        .build();
    let config = &mut Config::default();
    #[cfg(feature = "native")]
    let mut config = config;
    let writable = restore(&hw.storage, config);
    hw.leds.paint = config.paint;
    hw.leds.edge_paint = config.edge_colours();
    hw.leds.fps = config.fps;
    let mut dirty = None;
    let mut save_failed = false;
    let mut session = Session::default();
    let mut applying = false;
    #[cfg(feature = "native")]
    let mut candidate = &mut Config::default();
    let mut engine = Engine::new(config.settings);
    let mut queue = [Event::Hid(Report::default()); 64];
    let mut typing = isycat::typing::Typing::new(config.timing);
    let mut text_base = Report::default();
    let mut player = keyboard_core::macros::Player::default();
    let mut resume = None;
    let mut game = config.game;
    let mut locks = 0;
    let mut toggle_num = false;
    let (mut head, mut len) = (0usize, 0usize);
    let mut last = Report::default();
    let mut boot_slots = [0; 8];
    let mut last_write = 0u32;
    let mut cycles = DWT::cycle_count();
    let mut now = 0u32;
    let mut use_nkro = config.nkro;
    let mut configured = false;
    let mut online = false;
    let mut wake = isycat::board::wake::Wake::default();
    let mut held_at_sleep = [0u32; 11];
    let mut power = isycat::board::power::Power::new();
    let mut last_cc = 0u32;
    let mut debug = false;
    let mut last_power = 0u32;
    let mut active_since = None;
    let mut awake = false;
    let mut previous = [0u32; 11];
    let mut painted = [0u32; 11];
    let mut paint_at = 0u32;
    loop {
        let elapsed = DWT::cycle_count().wrapping_sub(cycles) / 120000;
        now = now.wrapping_add(elapsed);
        cycles = cycles.wrapping_add(elapsed * 120000);
        device.poll(&mut [&mut keyboard, &mut raw, &mut consumer, &mut nkro]);
        let active = device.state() == UsbDeviceState::Configured && hardware::usb_active();
        if active {
            if !configured {
                configured = true;
                last = Report::default();
                boot_slots = [0; 8];
                use_nkro = config.nkro && !keyboard.boot_protocol();
            }
            if !online {
                // Do not replay old keystrokes to a newly configured host.
                queue[0] = Event::Hid(engine.report());
                head = 0;
                len = 1;
            }
        } else if configured && device.state() != UsbDeviceState::Suspend {
            if device.state() != UsbDeviceState::Configured {
                configured = false;
                locks = 0;
            }
        }
        if online && !active {
            held_at_sleep = previous;
            session = Session::default();
            typing = isycat::typing::Typing::new(config.timing);
            player = Default::default();
            resume = None;
            toggle_num = false;
        }
        online = active;
        // The accepted commit owns the journal until readback. A USB reset
        // drops its pending reply but cannot undo pages already programmed.
        let mut changed = false;
        let mut journal_step = applying;
        if journal_step {
            save_failed = hw.storage.poll_save().is_err();
            if !hw.storage.saving() {
                applying = false;
                if save_failed {
                    if let Some(reply) = &mut raw.pending {
                        reply[0] = 0xfe;
                    }
                } else {
                    #[cfg(feature = "native")]
                    core::mem::swap(&mut config, &mut candidate);
                    game.active = config.game.active;
                    dirty = None;
                    changed = true;
                }
            }
        }
        if online && !journal_step {
            if let Some(mut packet) = raw.receive(|command| {
                // Finish a previous autosave before checking D5's stale-edit
                // guard. Never drain the journal in a single scan.
                if cfg!(feature = "native") && command == 0xd5 && hw.storage.saving() {
                    journal_step = true;
                    save_failed = hw.storage.poll_save().is_err();
                    return false;
                }
                true
            }) {
                let p = &mut packet;
                let status = Status {
                    uptime: now,
                    matrix: previous,
                    locks,
                    millivolts: power.millivolts(config.vbus_at_5v),
                    adc: power.adc().unwrap_or(0),
                    flags: power.extra() as u8
                        | (u8::from(power.current() < isycat::board::CURRENT_LIMIT) << 1)
                        | (u8::from(!power.enabled()) << 2)
                        | (u8::from(debug) << 3)
                        | (u8::from(!writable) << 4)
                        | (u8::from(save_failed) << 5)
                        | (u8::from(dirty.is_some() || hw.storage.saving()) << 6),
                    game: game.active,
                };
                let commit = cfg!(feature = "native") && matches!(p[0], 0xd5 | 0xd8);
                #[cfg(feature = "native")]
                if commit {
                    let accepted = session.prepare_commit(config, candidate, p, status, |data| {
                        save_failed = !writable
                            || !isycat::persistence::save(data, |b| {
                                hw.storage.begin_save(b).is_ok()
                            });
                        !save_failed
                    });
                    journal_step = accepted;
                    if accepted && p[0] == 0xd8 {
                        // Any older autosave owns a separate copy. Let it finish
                        // independently while the new settings await idle time.
                        core::mem::swap(&mut config, &mut candidate);
                        game.active = config.game.active;
                        dirty = Some(now);
                        changed = true;
                    } else {
                        applying = accepted;
                    }
                }
                if !commit && session.transfer(config, p, status) {
                    changed = true;
                    match p[..3] {
                        [7, 0, 16] => paint_at = now,
                        [7, 0, 60] => {
                            if config.game.active != game.active {
                                toggle_num = game.toggle(&mut typing);
                            }
                        }
                        [7, 0, 20] => dirty = Some(now),
                        [7, ..] => {}
                        _ => dirty = Some(now),
                    }
                }
                raw.pending = Some(packet);
            }
        }
        if changed {
            engine.settings = config.settings;
            typing.timing = config.timing;
            let active = game.active;
            game = config.game;
            game.active = active;
            hw.leds.paint = config.paint;
            hw.leds.edge_paint = config.edge_colours();
            hw.leds.fps = config.fps;
        }
        if online {
            if !applying {
                raw.flush();
            }
            if last == Report::default() && len == 0 && !typing.busy() && resume.is_none() {
                use_nkro = config.nkro && !keyboard.boot_protocol()
            }
            if let Some(bits) = keyboard.lights.take().or(nkro.lights.take()) {
                locks = bits
            }
        }
        game.sync(&mut engine, &typing, locks, now);
        {
            let mut rows = if awake && power.enabled() && hw.leds.service(now) {
                let mut light = config.light;
                light.show_paint |= config.paint_mode;
                hardware::scan_with(&mut hw.matrix, || {
                    hw.leds.render_one(light, locks, game.active && game.led);
                })
            } else {
                hardware::scan(&mut hw.matrix)
            };
            if !online && configured && device.remote_wakeup_enabled() && hardware::usb_suspended()
            {
                let mut pressed = false;
                for (held, row) in held_at_sleep.iter_mut().zip(rows) {
                    *held &= row;
                    pressed |= row & !*held != 0;
                }
                if wake.poll(now, true, pressed, config.settings.debounce) {
                    hardware::request_resume();
                }
            } else {
                wake = Default::default();
            }
            let micros = now
                .wrapping_mul(1000)
                .wrapping_add(DWT::cycle_count().wrapping_sub(cycles) / 120);
            if writable
                && !journal_step
                && (hw.storage.saving() || dirty.is_some_and(|at| now.wrapping_sub(at) >= 1000))
                && (!awake || !power.enabled() || hw.leds.between_frames())
                && rows == [0; 11]
                && last == Report::default()
                && len == 0
                && !typing.busy()
                && resume.is_none()
            {
                if hw.storage.saving() {
                    save_failed = hw.storage.poll_save().is_err();
                } else {
                    dirty = None;
                    save_failed = config.encode().is_none_or(|bytes| {
                        !isycat::persistence::save(&bytes, |b| hw.storage.begin_save(b).is_ok())
                    });
                }
            }
            if now.wrapping_sub(paint_at) > 60_000 {
                config.paint_mode = false;
            }
            if rows != previous {
                let mut hit = None;
                for (row, (&bits, &old)) in rows.iter().zip(&previous).enumerate() {
                    let mut pressed = bits & !old;
                    while pressed != 0 {
                        let k = row * COLS + pressed.trailing_zeros() as usize;
                        pressed &= pressed - 1;
                        let index = KEY_LED[k];
                        if index == u8::MAX {
                            continue;
                        }
                        hit = hit.max(Some(index));
                        if online && config.paint_mode {
                            painted[k / 8] |= 1 << (k % 8);
                            config.paint_slots[k] = config.brush;
                            config.paint[k] = config
                                .brush
                                .checked_sub(1)
                                .map(|i| config.palette[i as usize]);
                            hw.leds.paint[k] = config.paint[k];
                            paint_at = now;
                            dirty = Some(now);
                        }
                    }
                }
                if let Some(index) = hit {
                    let led = &isycat::LEDS[usize::from(index)];
                    hw.leds.hit = Some(isycat::lighting::Hit {
                        at: now,
                        x: led.x,
                        y: led.y,
                    });
                }
                previous = rows;
            }
            for (row, blocked) in rows.iter_mut().zip(&mut painted) {
                *blocked &= *row;
                *row &= !*blocked;
            }
            let mut mods = engine.report().mods;
            engine.scan_micros(&config.map, &rows, COLS, now, micros, |event| match event {
                _ if !online => {}
                event @ (Event::Hid(_)
                | Event::Text(..)
                | Event::TapDelay
                | Event::Action(0x7700..=0x7707)) => {
                    if let Event::Hid(report) = event {
                        mods = report.mods;
                    }
                    // When a burst exceeds capacity, retain the final key state.
                    if len == queue.len() && !matches!(event, Event::Hid(_)) {
                        return;
                    }
                    let i = (head + len.min(queue.len() - 1)) % queue.len();
                    queue[i] = event;
                    len = (len + 1).min(queue.len());
                }
                Event::Action(c @ 0x7820..=0x782a) => {
                    dirty = Some(now);
                    config.light.action(c)
                }
                Event::Action(0x7c00) => isycat::board::mcu::bootloader::jump(),
                Event::Action(0x7e02) => debug = !debug,
                Event::Action(0x7e00) if mods & 0x11 != 0 && mods & 0x22 != 0 => {
                    dirty = Some(now);
                    config.extra_port = !config.extra_port
                }
                Event::Action(0x7e01) if mods & 0x11 != 0 && mods & 0x22 != 0 => {
                    dirty = Some(now);
                    config.power_limit = !config.power_limit;
                }
                Event::Action(0x7e0e) => toggle_num = game.toggle(&mut typing),
                Event::Action(0x7013)
                    if last == Report::default() && len == 0 && !typing.busy() =>
                {
                    dirty = Some(now);
                    config.nkro = !config.nkro
                }
                _ => {}
            });
        }
        if !online {
            engine.discard_taps();
            len = 0;
        } else {
            if use_nkro && keyboard.boot_protocol() {
                // BIOS and pre-boot hosts read only the boot keyboard interface.
                if nkro.report(now, &[0; 29]) {
                    use_nkro = false;
                    boot_slots = [0; 8];
                    last.keys.fill(0);
                    last.mods = 0;
                    if len == 0 && !typing.busy() {
                        queue[head] = Event::Hid(engine.report());
                        len = 1;
                    }
                }
            }
            let before = last;
            let mut send = |r: Report| {
                if r.consumer != last.consumer && consumer.report(now, &r.consumer.to_le_bytes()) {
                    last.consumer = r.consumer
                }
                if last.keys != r.keys || last.mods != r.mods {
                    let sent = if use_nkro {
                        let mut bytes = [0; 29];
                        bytes[0] = r.mods;
                        bytes[1..].copy_from_slice(&r.keys);
                        nkro.report(now, &bytes)
                    } else {
                        let packet = r.boot_after(boot_slots);
                        let sent = keyboard.report(now, &packet);
                        if sent {
                            boot_slots = packet;
                        }
                        sent
                    };
                    if sent {
                        last.mods = r.mods;
                        last.keys = r.keys
                    }
                }
                last == r
            };
            if player.busy() {
                player.poll(now, config.timing.key_ms, &mut send);
            } else if let Some(report) = resume {
                if send(report) {
                    resume = None;
                }
            } else if typing.busy() || len == 0 {
                // Later physical changes are already queued. Restoring the
                // latest scan here would send them twice and out of order.
                if !typing.busy() {
                    // A delayed Num Lock restore starts its own transaction.
                    text_base = engine.report();
                }
                typing.poll(now, locks, text_base, &mut send);
            }
            let ready = !typing.busy() && resume.is_none();
            // A delay occupies no USB slot. At its deadline, let the next
            // report use this scan. If the endpoint is busy, the report
            // stays at the head and the delay isn't restarted.
            if ready
                && len > 0
                && matches!(queue[head], Event::TapDelay)
                && now.wrapping_sub(last_write) >= config.timing.key_ms
            {
                head = (head + 1) % queue.len();
                len -= 1;
            }
            if ready && len > 0 {
                let done = match queue[head] {
                    Event::Action(code @ 0x7700..=0x7707) => {
                        if send(Report::default()) {
                            resume = Some(before);
                            player.start(&config.macros, usize::from(code - 0x7700));
                            true
                        } else {
                            false
                        }
                    }
                    Event::Text(slot, shift) => {
                        let t = &config.texts[slot];
                        let text = if shift && !t.shift().is_empty() {
                            t.shift()
                        } else {
                            t.plain()
                        };
                        if text.is_empty() {
                            true
                        } else if send(Report { mods: 0, ..before }) {
                            text_base = before;
                            typing.start_after_release(text);
                            true
                        } else {
                            false
                        }
                    }
                    Event::Hid(r) => {
                        let sent = send(r);
                        if sent {
                            last_write = now;
                        }
                        sent
                    }
                    Event::TapDelay => false,
                    _ => true,
                };
                if done {
                    head = (head + 1) % queue.len();
                    len -= 1
                }
            }
            if configured {
                if use_nkro {
                    nkro.repeat_if_due(now);
                } else {
                    keyboard.repeat_if_due(now);
                }
                consumer.repeat_if_due(now);
            }
            if toggle_num
                && len == 0
                && !typing.busy()
                && resume.is_none()
                && engine.report() == Report::default()
            {
                let mut r = Report::default();
                r.add(0x53);
                queue[head] = Event::Hid(r);
                queue[(head + 1) % queue.len()] = Event::TapDelay;
                queue[(head + 2) % queue.len()] = Event::Hid(Report::default());
                len = 3;
                toggle_num = false;
            }
        }
        if now.wrapping_sub(last_power) > 5 {
            last_power = now;
            let raw = hardware::sample(&hw.adc, hardware::VBUS);
            power.sample(raw, &mut config.power_limit, &mut config.extra_port);
            hw.leds.request_current(power.current());
        }
        if now.wrapping_sub(last_cc) > 10 {
            last_cc = now;
            let sample = hardware::sample(
                &hw.adc,
                if hw.port_one {
                    hardware::CC2
                } else {
                    hardware::CC1
                },
            );
            power.port(sample, config.extra_port);
        }
        if !online {
            active_since = None;
            awake = false;
        } else if !awake {
            awake = now.wrapping_sub(*active_since.get_or_insert(now)) > 250;
        }
        {
            let bits = hw.shift.bits;
            let extra = if hw.port_one { 0x100 } else { 0x200 };
            let mut next = if awake && power.enabled() {
                bits | 16
            } else {
                bits & !16
            };
            if power.extra() {
                next = (next | extra) & !0x400
            } else {
                next = (next & !extra) | 0x400
            }
            if next != bits {
                hw.shift.write(next)
            }
        }
    }
}

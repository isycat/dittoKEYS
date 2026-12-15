use isycat::{
    COLS, DEFAULT, SETTINGS,
    board::{
        hardware::{self},
        mcu::{cortex_m::peripheral::DWT, hid::*, usb_device::prelude::*},
    },
};
use keyboard_core::engine::{Engine, Event, Report};

#[cortex_m_rt::entry]
fn main() -> ! {
    let mut hw = hardware::init();
    let bus = &hw.bus;
    let mut keyboard = Hid::new(bus, KEYBOARD, 8);
    let mut consumer = Hid::new(bus, CONSUMER, 2);
    let mut raw = Hid::new(bus, RAW, 32);
    let mut nkro = Hid::new(bus, NKRO, 29);
    let mut device = UsbDeviceBuilder::new(bus, UsbVidPid(hardware::VID, hardware::PID))
        .strings(&[StringDescriptors::default()
            .manufacturer(hardware::MAKER)
            .product(hardware::PRODUCT)])
        .unwrap()
        .device_release(0x101)
        .max_packet_size_0(64)
        .unwrap()
        .build();
    let mut map = DEFAULT;
    let mut engine = Engine::new(SETTINGS);
    let mut queue = [Event::Hid(Report::default()); 64];
    let mut typing = isycat::typing::Typing::new(isycat::TIMING);
    let mut game = isycat::GAME;
    let mut locks = 0;
    let mut toggle_num = false;
    let (mut head, mut len) = (0usize, 0usize);
    let mut last = Report::default();
    let mut cycles = DWT::cycle_count();
    let mut now = 0u32;
    let mut use_nkro = false;
    let mut light = isycat::lighting::Light {
        scroll: Some([0, 255, 255]),
        game: Some([85, 255, 255]),
        ..Default::default()
    };
    let mut last_power = 0u32;
    let mut previous = [0u32; 11];
    loop {
        let elapsed = DWT::cycle_count().wrapping_sub(cycles) / 120000;
        now = now.wrapping_add(elapsed);
        cycles = cycles.wrapping_add(elapsed * 120000);
        device.poll(&mut [&mut keyboard, &mut raw, &mut consumer, &mut nkro]);
        raw.service(|p| isycat::handle(&mut map, p));
        if let Some(bits) = keyboard.lights.take().or(nkro.lights.take()) {
            locks = bits
        }
        game.sync(&mut engine, &typing, locks, now);
        let mut send = |r: Report| {
            if r.consumer != last.consumer && consumer.send(&r.consumer.to_le_bytes()) {
                last.consumer = r.consumer
            }
            if last.keys != r.keys || last.mods != r.mods {
                let sent = if use_nkro {
                    let mut bytes = [0; 29];
                    bytes[0] = r.mods;
                    bytes[1..].copy_from_slice(&r.keys);
                    nkro.send(&bytes)
                } else {
                    keyboard.send(&r.boot())
                };
                if sent {
                    last.mods = r.mods;
                    last.keys = r.keys
                }
            }
            last == r
        };
        if typing.busy() || len == 0 {
            typing.poll(now, locks, engine.report(), &mut send);
        }
        if !typing.busy() && len > 0 {
            let done = match queue[head] {
                Event::Text(text) => {
                    if send(Report::default()) {
                        typing.start(text);
                        true
                    } else {
                        false
                    }
                }
                Event::Hid(r) => send(r),
                _ => true,
            };
            if done {
                head = (head + 1) % queue.len();
                len -= 1
            }
        }
        if toggle_num && len == 0 && !typing.busy() && engine.report() == Report::default() {
            let mut r = Report::default();
            r.add(0x53);
            queue[head] = Event::Hid(r);
            queue[(head + 1) % queue.len()] = Event::Hid(Report::default());
            len = 2;
            toggle_num = false;
        }
        if now.wrapping_sub(last_power) >= 5 {
            last_power = now;
            let raw = hardware::sample(&hw.adc, 12);
            hw.leds.power(raw);
            let bits = hw.shift.bits;
            let next = if raw < 2200 { bits & !16 } else { bits | 16 };
            if next != bits {
                hw.shift.write(next)
            }
        }
        hw.leds.tick(now, light, locks, game.active && game.led);
        {
            let rows = hardware::scan(&mut hw.matrix);
            if rows != previous {
                for led in &isycat::LEDS[..87] {
                    let k = led.key.unwrap();
                    if (rows[k / 8] & !previous[k / 8]) & (1 << (k % 8)) != 0 {
                        hw.leds.hit = Some(isycat::lighting::Hit {
                            at: now,
                            x: led.x,
                            y: led.y,
                        })
                    }
                }
                previous = rows;
            }
            engine.scan(&map, &rows, COLS, now, |event| match event {
                event @ (Event::Hid(_) | Event::Text(_)) => {
                    let i = (head + len.min(queue.len() - 1)) % queue.len();
                    queue[i] = event;
                    len = (len + 1).min(queue.len());
                }
                Event::Action(c @ 0x7820..=0x782a) => light.action(c),
                Event::Action(0x7e0e) => toggle_num = game.toggle(&mut typing),
                Event::Action(0x7013)
                    if last == Report::default() && len == 0 && !typing.busy() =>
                {
                    use_nkro = !use_nkro
                }
                _ => {}
            });
        }
    }
}

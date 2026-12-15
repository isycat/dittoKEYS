use isycat::{
    COLS, DEFAULT, SETTINGS,
    board::{
        hardware::{self, Delay},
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
    let mut queue = [Report::default(); 32];
    let (mut head, mut len) = (0usize, 0usize);
    let mut last = Report::default();
    let mut cycles = DWT::cycle_count();
    let mut now = 0u32;
    let mut use_nkro = false;
    loop {
        let elapsed = DWT::cycle_count().wrapping_sub(cycles) / 120000;
        now = now.wrapping_add(elapsed);
        cycles = cycles.wrapping_add(elapsed * 120000);
        device.poll(&mut [&mut keyboard, &mut raw, &mut consumer, &mut nkro]);
        raw.service(|p| isycat::handle(&mut map, p));
        if len > 0 {
            let r = queue[head];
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
            if last == r {
                head = (head + 1) % queue.len();
                len -= 1
            }
        }
        if let Ok(rows) = hw.matrix.scan(&mut Delay) {
            engine.scan(&map, &rows, COLS, now, |event| match event {
                Event::Hid(r) => {
                    let i = (head + len.min(queue.len() - 1)) % queue.len();
                    queue[i] = r;
                    len = (len + 1).min(queue.len());
                }
                Event::Action(0x7013) if last == Report::default() && len == 0 => {
                    use_nkro = !use_nkro
                }
                _ => {}
            });
        }
    }
}

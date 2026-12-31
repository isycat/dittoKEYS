#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(not(target_os = "none"))]
fn main() {
    eprintln!("Build this for thumbv7em-none-eabihf.");
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop()
    }
}

#[cfg(target_os = "none")]
#[cortex_m_rt::entry]
fn main() -> ! {
    use gmmk_pro::hid::{Clock, Hid};
    use gmmk_pro::usb_device::prelude::*;
    use keyboard_core::engine::{Engine, Event};
    use my_board::{COLS, DEFAULT, NAME, PID, RELEASE, ROWS, SETTINGS, VID, prepare, scan};
    use stm32f303::{bootloader, startup};

    // SAFETY: the only reset entry point. memory.x reserves the request words.
    unsafe { bootloader::enter_if_requested() };
    // SAFETY: nothing else owns the peripherals.
    let (mut pins, bus) = unsafe { startup::start() }.expect("clock startup failed");
    let mut keys = Hid::keyboard(&bus);
    let mut consumer = Hid::consumer(&bus);
    let mut usb = UsbDeviceBuilder::new(&bus, UsbVidPid(VID, PID))
        .device_release(RELEASE)
        .max_packet_size_0(64)
        .unwrap()
        .strings(&[StringDescriptors::default().product(NAME)])
        .unwrap()
        .build();
    prepare(&mut pins);
    startup::attach(&mut pins);

    let mut clock = Clock::new(startup::CPU_HZ);
    let mut engine = Engine::new(SETTINGS);
    // Room for every key to change in one scan.
    let mut queue = [Event::TapDelay; 6 * ROWS * COLS + 24];
    let (mut next, mut len) = (0, 0);
    let (mut last_keys, mut last_consumer, mut sent_ms) = ([0; 8], 0, 0);
    loop {
        usb.poll(&mut [&mut keys, &mut consumer]);
        let (ms, us) = clock.sample(startup::cycles());
        if usb.state() != UsbDeviceState::Configured {
            continue;
        }
        keys.repeat_if_due(ms);
        consumer.repeat_if_due(ms);

        // Send what the last scan produced before scanning again.
        if next < len {
            let done = match queue[next] {
                Event::Hid(report) => {
                    let now = report.boot_after(last_keys);
                    if now != last_keys && keys.send(ms, &now) {
                        (last_keys, sent_ms) = (now, ms);
                    }
                    if report.consumer != last_consumer
                        && consumer.send(ms, &report.consumer.to_le_bytes())
                    {
                        (last_consumer, sent_ms) = (report.consumer, ms);
                    }
                    now == last_keys && report.consumer == last_consumer
                }
                Event::TapDelay => ms.wrapping_sub(sent_ms) >= 5,
                // SAFETY: only a key bound to Bootloader sends this.
                Event::Action(0x7c00) => unsafe { bootloader::request() },
                // Typed text: see `keyboard_core::typing` and isycat/src/firmware.rs.
                Event::Text(..) | Event::Action(_) => true,
            };
            next += usize::from(done);
            continue;
        }
        (next, len) = (0, 0);
        let rows = scan(&mut pins, startup::delay_us);
        engine.scan_micros(&DEFAULT, &rows, COLS, ms, us, |event| {
            queue[len] = event;
            len += 1;
        });
    }
}

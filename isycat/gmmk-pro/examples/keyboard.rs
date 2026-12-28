//! Personal GMMK Pro images. Select the MCU target and plate before linking.
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

#[cfg(not(target_os = "none"))]
fn main() {
    eprintln!("Select thumbv7em-none-eabihf for rev1 or thumbv7m-none-eabi for rev2.");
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
    use board::{input::Inputs, leds::Leds};
    use gmmk_pro::{
        hid::{Clock, Hid},
        usb_device::prelude::*,
    };
    use isycat_gmmk_pro::Session;
    use mcu::{
        bootloader,
        startup::{self, cycles, delay_us},
    };
    #[cfg(target_abi = "eabihf")]
    use {gmmk_pro_rev1 as board, stm32f303 as mcu};
    #[cfg(target_abi = "eabi")]
    use {gmmk_pro_rev2 as board, wb32f3g71 as mcu};
    // SAFETY: sole reset entry point with the matching MCU memory map.
    unsafe { bootloader::enter_if_requested() };
    // SAFETY: no other peripheral owners or interrupt handlers are active.
    let (mut io, bus) = unsafe { startup::start() }.expect("clock startup failed");
    let mut keys = Hid::keyboard_nkro(&bus);
    let mut consumer = Hid::consumer(&bus);
    #[cfg(feature = "via")]
    let mut raw = Hid::raw(&bus);
    let mut device = UsbDeviceBuilder::new(&bus, UsbVidPid(board::VID, board::PID))
        .device_release(board::RELEASE)
        .max_packet_size_0(64)
        .unwrap()
        .strings(&[StringDescriptors::default()
            .manufacturer("Glorious")
            .product(board::NAME)])
        .unwrap()
        .build();
    let mut clock = Clock::new(startup::CPU_HZ);
    let mut app = Session::<board::Board, { cfg!(feature = "emdash") }>::default();
    startup::attach(&mut io);
    let mut inputs = Inputs::new(io, delay_us);
    let mut drivers = None;
    let mut connected = false;
    let mut previous = [0; 8];
    let mut last_frame = 0;
    loop {
        device.poll(&mut [
            &mut keys,
            &mut consumer,
            #[cfg(feature = "via")]
            &mut raw,
        ]);
        let (ms, _) = clock.sample(cycles());
        if device.state() != UsbDeviceState::Configured {
            if connected {
                app.disconnect(&mut inputs);
                previous.fill(0);
                if let Some(mut leds) = drivers.take() {
                    let _ = Leds::flush(&mut leds, inputs.led_bus(), &board::frames(|_| [0; 3]));
                }
                connected = false;
            }
            continue;
        }
        if !connected {
            connected = true;
            drivers = Leds::init(inputs.led_bus(), delay_us, board::leds::MAX_CURRENT).ok();
            last_frame = ms.wrapping_sub(16);
        }
        #[cfg(feature = "via")]
        // The example keeps edits in RAM and cannot acknowledge a durable save.
        raw.exchange(ms, |p| app.via(ms, p, |_| false));
        let locks = keys.lock_lights();
        if app.poll(
            ms,
            locks,
            |report, nkro| {
                let boot = report.boot_after(previous);
                let ok = if keys.boot_protocol() {
                    keys.send(ms, &boot)
                } else {
                    let mut packet = [0; 29];
                    packet[0] = report.mods;
                    if nkro {
                        packet[1..].copy_from_slice(&report.keys);
                    } else {
                        for &key in &boot[2..] {
                            if key != 0 {
                                packet[1 + usize::from(key / 8)] |= 1 << (key % 8);
                            }
                        }
                    }
                    keys.send(ms, &packet)
                };
                if ok {
                    previous = boot;
                }
                ok
            },
            |c| consumer.send(ms, &c),
        ) {
            // SAFETY: only a physical bootloader binding reaches this branch.
            unsafe { bootloader::request() }
        }
        keys.repeat_if_due(ms);
        consumer.repeat_if_due(ms);
        let _ = app.scan(
            &mut inputs,
            delay_us,
            || clock.sample(cycles()),
            &board::LEDS,
        );
        if ms.wrapping_sub(last_frame) >= 16
            && let Some(leds) = &mut drivers
        {
            last_frame = ms;
            let frames = app.lights.frames(
                app.keyboard.map(),
                &board::LEDS,
                locks & 4 != 0,
                ms,
                app.hit,
            );
            let _ = leds.flush(inputs.led_bus(), &frames);
        }
    }
}

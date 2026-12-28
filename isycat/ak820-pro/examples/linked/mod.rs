//! Cortex-M0 link check for the wireless path. No USB endpoint, flashing
//! support or nonvolatile writes. This is deliberately not a release image.
use ak820_pro::{Dispatcher, Knob, Link, Slot, Switches, TextTiming, lcd::Display, scan::Scanner};
use sn32f290::hardware::{Peripherals, peripherals};

#[unsafe(link_section = ".vectors")]
#[used]
static VECTORS: [extern "C" fn() -> !; 46] = [halt; 46];

extern "C" fn halt() -> ! {
    loop {
        core::hint::spin_loop()
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    halt()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn Reset() -> ! {
    unsafe extern "C" {
        static __data_load: u8;
        static mut __data: u8;
        static mut __data_end: u8;
        static mut __bss: u8;
        static mut __bss_end: u8;
    }
    // SAFETY: check.ld supplies non-overlapping regions. No peripheral or
    // interrupt uses RAM before the initial copy and zero-fill finish.
    unsafe {
        let data = &raw mut __data;
        let bss = &raw mut __bss;
        core::ptr::copy_nonoverlapping(
            &raw const __data_load,
            data,
            (&raw mut __data_end) as usize - data as usize,
        );
        core::ptr::write_bytes(bss, 0, (&raw mut __bss_end) as usize - bss as usize);
    }
    // SAFETY: one owner from reset, all peripheral access stays in this loop.
    let Ok(Peripherals {
        mut clock,
        uart,
        spi,
        spi1,
        gpio,
    }) = (unsafe { peripherals() })
    else {
        halt()
    };
    let mut scanner = Scanner::new(gpio);
    let (a, b) = scanner.encoder();
    let mut dispatch = Dispatcher::with_keymap(
        &isycat_ak820_pro::DEFAULT,
        scanner.panel(),
        Knob::new(a, b),
        Slot::One,
        TextTiming {
            host: Default::default(),
            key_ms: 2,
            confirm_ms: 100,
            restore_ms: 500,
        },
        clock.millis(),
    );
    let mut link = Link::new(uart);
    let mut switches = Switches::default();
    let mut flash = ak820_pro::assets::Flash::new(spi1);
    let panel = Display::init(spi, super::PANEL, |ms| {
        let start = clock.millis();
        while clock.millis().wrapping_sub(start) < u32::from(ms) {
            link.poll(&mut dispatch, clock.millis(), 0, |_| false);
        }
    });
    if let Ok(mut panel) = panel {
        // Stock asset 6 is the full-screen startup picture. Never illuminate
        // a panel when the external image is absent, malformed or incomplete.
        if let Ok(image) = ak820_pro::assets::Asset::find(&mut flash, 6)
            && image.size() == (128, 128)
            && image
                .paint(&mut flash, &mut panel, 0, (0, 0), || {
                    link.poll(&mut dispatch, clock.millis(), 0, |_| false);
                })
                .is_ok()
        {
            panel.backlight(true);
        }
    }
    let mut pending = None;
    loop {
        let keys = scanner.scan(clock.millis(), |us| {
            clock.delay_us(us);
            if us > 1 {
                link.poll(&mut dispatch, clock.millis(), 0, |_| false);
            }
        });
        if scanner.panel().mode != dispatch.panel().mode {
            pending = None;
        }
        dispatch.set_panel(scanner.panel());
        let (a, b) = scanner.encoder();
        let _ = dispatch.knob(a, b);
        let snapshot = pending.unwrap_or(keys);
        pending = switches
            .update(snapshot, &mut dispatch, clock.millis(), |_, _| {})
            .err()
            .map(|_| snapshot);
        link.poll(&mut dispatch, clock.millis(), 0, |_| false);
    }
}

use crate::{ADDRESSES, CURRENT_LIMIT, LED_FPS, LEDS, frame_timer::FrameTimer, hardware::LedBus};
use is31fl3733::{Channels, Frame};
use keyboard_core::lighting::{Hit, Light, Rgb};
use samd51j18a::{cortex_m, hal::pac};

/// Derive each driver's output mask from the same wiring used to render PWM.
pub(crate) const CHANNELS: [Channels; ADDRESSES.len()] = {
    let mut drivers = [Channels::NONE; ADDRESSES.len()];
    let mut i = 0;
    while i < LEDS.len() {
        let led = LEDS[i];
        let mut colour = 0;
        while colour < led.sw.len() {
            assert!(
                drivers[led.chip].enable(led.cs, led.sw[colour]),
                "invalid or duplicate LED channel"
            );
            colour += 1;
        }
        i += 1;
    }
    drivers
};

#[repr(C, align(16))]
#[derive(Default)]
struct Descriptor {
    flags: u16,
    count: u16,
    source: u32,
    destination: u32,
    next: u32,
}
#[derive(Default)]
struct Memory {
    descriptor: Descriptor,
    writeback: Descriptor,
}
pub struct Lighting {
    dma: pac::Dmac,
    _bus: LedBus,
    memory: &'static mut Memory,
    buffer: &'static mut [u8; 193],
    frames: [Frame; 2],
    phase: u8,
    rendered: usize,
    timer: FrameTimer,
    pub fps: u8,
    current: u8,
    requested: u8,
    pub paint: [Option<Rgb>; 88],
    pub edge_paint: [Option<Rgb>; 32],
    pub hit: Option<Hit>,
}
impl Lighting {
    pub(crate) fn new(dma: pac::Dmac, bus: LedBus) -> Self {
        let memory = cortex_m::singleton!(:Memory=Memory::default()).unwrap();
        let buffer = cortex_m::singleton!(:[u8;193]=[0;193]).unwrap();
        dma.ctrl().write(|w| w.swrst().set_bit());
        while dma.ctrl().read().swrst().bit_is_set() {}
        // Channel zero is the only enabled channel. Both descriptor addresses are
        // stable and 16-byte aligned, and DMA never writes to the source buffer.
        unsafe {
            dma.baseaddr()
                .write(|w| w.bits(core::ptr::addr_of!(memory.descriptor) as u32));
            dma.wrbaddr()
                .write(|w| w.bits(core::ptr::addr_of!(memory.writeback) as u32));
        }
        dma.channel(0)
            .chctrla()
            .write(|w| w.trigsrc().sercom1_tx().trigact().burst());
        dma.ctrl()
            .write(|w| w.lvlen0().set_bit().dmaenable().set_bit());
        Self {
            dma,
            _bus: bus,
            memory,
            buffer,
            frames: [Frame::OFF; 2],
            phase: 0,
            rendered: 0,
            timer: FrameTimer::default(),
            fps: LED_FPS,
            current: 0,
            requested: 0,
            paint: [None; 88],
            edge_paint: [None; 32],
            hit: None,
        }
    }
    pub fn request_current(&mut self, value: u8) {
        self.requested = value.min(CURRENT_LIMIT);
    }
    /// Once the second PWM page is queued, DMA can finish the frame even
    /// while the processor is busy committing settings.
    pub fn between_frames(&self) -> bool {
        self.phase == 0 && self.rendered == 0
    }
    /// Compute one pixel without touching the I2C bus or the active DMA buffer.
    pub fn render_one(&mut self, light: Light, locks: u8, game: bool) {
        let Some(led) = LEDS.get(self.rendered) else {
            return;
        };
        let indicator = match led.key {
            Some(54) if locks & 4 != 0 => light.scroll,
            Some(24) if locks & 2 != 0 => light.caps,
            Some(1) if game => light.game,
            _ => None,
        };
        let paint = match led.key {
            Some(k) => self.paint[k],
            None => self.edge_paint[crate::edge_index(led.perimeter)],
        };
        let rgb = light.pixel(*led, self.timer.last, self.hit, paint, indicator);
        self.frames[led.chip].set(led.cs, led.sw, rgb);
        self.rendered += 1;
    }

    /// Service the bus once. A true result schedules pixel work for this scan.
    pub fn service(&mut self, now: u32) -> bool {
        let channel = self.dma.channel(0);
        if channel.chctrla().read().enable().bit_is_set() {
            return false;
        }
        // The HAL I2C bus stays exclusively owned here. Wait for the final
        // hardware STOP after the last DMA beat before starting the next packet.
        let i2c = unsafe { &*pac::Sercom1::ptr() }.i2cm();
        if i2c.status().read().busstate().bits() != 1 || i2c.syncbusy().read().bits() != 0 {
            return false;
        }
        if self.phase == 0 && self.current > 0 && self.requested == 0 {
            self.current = 0;
            self.phase = 1;
        }
        if self.phase == 0 {
            if self.rendered < LEDS.len() {
                return self.rendered != 0 || self.timer.due(now, self.fps);
            }
            self.rendered = 0;
            self.phase = if self.current != self.requested {
                self.current = self.requested;
                1
            } else {
                11
            };
        }
        let (chip, n) = if self.phase <= 10 {
            let step = self.phase - 1;
            let cmd = match step % 5 {
                0 | 3 => [0xfe, 0xc5],
                1 => [0xfd, 3],
                2 => [1, self.current],
                _ => [0xfd, 1],
            };
            self.buffer[..2].copy_from_slice(&cmd);
            (usize::from(step / 5), 2)
        } else {
            let chip = usize::from(self.phase - 11);
            self.buffer.copy_from_slice(&self.frames[chip].0);
            (chip, 193)
        };
        self.phase = if self.phase == 12 { 0 } else { self.phase + 1 };
        self.memory.descriptor = Descriptor {
            flags: 0x401,
            count: n,
            source: self.buffer.as_ptr() as u32 + n as u32,
            destination: i2c.data().as_ptr() as u32,
            next: 0,
        };
        cortex_m::asm::dmb();
        channel.chctrla().modify(|_, w| w.enable().set_bit());
        // LENEN issues a STOP after n data bytes. The chip address occupies bits 1..7.
        i2c.addr().write(|w| unsafe {
            w.bits((u32::from(n) << 16) | 0x2000 | u32::from(ADDRESSES[chip]) * 2)
        });
        false
    }
}

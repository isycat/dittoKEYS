//! Clock tree setup. Boards normally only pick the crystal (or none).
pub struct Config { pub xosc32k: bool, pub cpu_hz: u32 }
impl Default for Config { fn default() -> Self { Self { xosc32k: true, cpu_hz: 120_000_000 } } }

pub struct Clocks { pub cpu_hz: u32, pub gclk: crate::hal::clock::v2::Tokens }
impl Clocks {
    pub fn init(_cfg: &Config, _dp: &mut crate::hal::pac::Peripherals, _cp: crate::hal::pac::CorePeripherals) -> Self {
        // DPLL0 120 MHz from XOSC32K (or OSCULP32K), DFLL48M in USB CRM for USB.
        todo!("ordinary atsamd-hal clock::v2 setup")
    }
}

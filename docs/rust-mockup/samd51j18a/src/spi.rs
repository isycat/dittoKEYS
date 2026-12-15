//! SPI master on a SERCOM (TX only is enough for shift registers).
//! Thin re-export with the pad/mux lookup done from pin names, so a board
//! YAML can say `spi: { sercom: 2, mosi: PA12, sck: PA13 }`.
pub use crate::hal::sercom::spi::{Config, Spi, TxOnly};

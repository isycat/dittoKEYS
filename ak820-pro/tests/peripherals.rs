use ak820_pro::assets::{ASSET_BASE, Asset, Error, Flash, Storage};
use ak820_pro::lcd::{Display, DrawError, Revision};
use ak820_pro::{Dispatcher, Knob, Link, Panel, Slot, State, TextTiming, Transmission};
use sn32f290::{Port, Register, Register::*, Registers, Spi0, Uart2};
use sn32f290::{Spi1, SpiBus};
use std::{cell::RefCell, collections::VecDeque};

#[derive(Default)]
struct Bank {
    writes: Vec<(Register, u32)>,
    rx: VecDeque<(u8, u32)>,
    tx_credit: u32,
    stuck_spi: bool,
    spi_reads: usize,
    spi_polls: usize,
    flash_rx: VecDeque<u8>,
}

impl Bank {
    fn bytes(&self, reg: Register) -> Vec<u8> {
        self.writes
            .iter()
            .filter_map(|&(r, b)| (r == reg).then_some(b as u8))
            .collect()
    }

    fn receive(&mut self, data: &[u8]) {
        self.rx.extend(data.iter().map(|&b| (b, 0)));
    }
}

struct Sim<'a>(&'a RefCell<Bank>);

impl Registers for Sim<'_> {
    fn read(&mut self, reg: Register) -> u32 {
        let mut b = self.0.borrow_mut();
        match reg {
            UartStatus => (u32::from(b.tx_credit != 0) << 5) | b.rx.front().map_or(0, |p| 1 | p.1),
            UartData => b.rx.pop_front().unwrap().0.into(),
            SpiStatus(_) => {
                b.spi_polls += 1;
                u32::from(b.stuck_spi) << 2
            }
            SpiData(SpiBus::One) => b.flash_rx.pop_front().unwrap().into(),
            SpiData(sn32f290::SpiBus::Zero) => {
                b.spi_reads += 1;
                0
            }
            _ => b
                .writes
                .iter()
                .rev()
                .find(|(r, _)| *r == reg)
                .map_or(1 << 20, |v| v.1),
        }
    }

    fn write(&mut self, reg: Register, value: u32) {
        let mut b = self.0.borrow_mut();
        if reg == UartData && b.writes.iter().any(|&(r, v)| r == UartControl && v == 0xc1) {
            b.tx_credit = b.tx_credit.checked_sub(1).expect("TX was full");
        }
        b.writes.push((reg, value));
    }
}

fn bluetooth() -> Dispatcher {
    Dispatcher::new(
        Panel::from_port_b(!(1 << 12)),
        Knob::new(true, true),
        Slot::Two,
        TextTiming {
            host: Default::default(),
            key_ms: 2,
            confirm_ms: 100,
            restore_ms: 500,
        },
        0,
    )
}

#[test]
fn spi1_read_preserves_spi0_and_releases_cs_after_timeout() {
    let bank = RefCell::new(Bank::default());
    let _panel = Spi0::new(Sim(&bank));
    let mut flash = Flash::new(Spi1::new(Sim(&bank)));
    bank.borrow_mut().flash_rx.extend([0, 0, 0, 0, 0x78, 0x56]);
    let mut dst = [0; 2];
    assert_eq!(flash.read(0xff_ffff, &mut dst), Err(Error::Bounds));
    flash.read(ASSET_BASE, &mut dst).unwrap();
    assert_eq!(dst, [0x78, 0x56]);
    assert_eq!(
        bank.borrow().bytes(SpiData(SpiBus::One)),
        [3, 0xce, 0, 0, 0xff, 0xff]
    );
    assert!(bank.borrow().writes.contains(&(SpiMux, 0x10753f)));
    bank.borrow_mut().stuck_spi = true;
    assert_eq!(flash.read(0, &mut dst), Err(Error::Timeout));
    assert_eq!(bank.borrow().writes.last(), Some(&(Set(Port::A), 1 << 13)));
}

struct Bytes(Vec<u8>);
impl Storage for Bytes {
    fn read(&mut self, addr: u32, dst: &mut [u8]) -> Result<(), Error> {
        let start = addr.checked_sub(ASSET_BASE).ok_or(Error::Bounds)? as usize;
        dst.copy_from_slice(self.0.get(start..start + dst.len()).ok_or(Error::Bounds)?);
        Ok(())
    }
}

#[test]
fn streamed_asset_swaps_pixels_and_rejects_bad_offsets_and_dimensions() {
    let mut flash = Bytes(vec![0; 4100]);
    flash.0[..6].copy_from_slice(b"AKAS\x01\x01");
    flash.0[8..24].copy_from_slice(&[4, 0, 0, 16, 0, 0, 2, 0, 1, 0, 0, 0, 0, 1, 0, 0]);
    flash.0[4096..].copy_from_slice(&[0x34, 0x12, 0xff, 0x7f]);
    assert_eq!(Asset::find(&mut flash, 3), Err(Error::Missing));
    let asset = Asset::find(&mut flash, 4).unwrap();
    let bank = RefCell::new(Bank::default());
    let mut lcd = Display::init(Spi0::new(Sim(&bank)), Revision::V2, |_| {}).unwrap();
    let mut services = 0;
    asset
        .paint(&mut flash, &mut lcd, 0, (126, 127), || services += 1)
        .unwrap();
    assert_eq!(services, 1);
    assert!(
        bank.borrow()
            .bytes(SpiData(SpiBus::Zero))
            .ends_with(&[0x2c, 0x12, 0x34, 0x7f, 0xff])
    );
    assert_eq!(
        asset.paint(&mut flash, &mut lcd, 0, (127, 127), || {}),
        Err(Error::Bounds)
    );
    for (offset, invalid) in [
        (0, 0),
        (4, 2),
        (5, 33),
        (10, 1),
        (11, 0),
        (12, 255),
        (13, 1),
        (14, 0),
        (15, 1),
        (16, 129),
        (21, 2),
    ] {
        let valid = core::mem::replace(&mut flash.0[offset], invalid);
        assert_eq!(Asset::find(&mut flash, 4), Err(Error::InvalidIndex));
        flash.0[offset] = valid;
    }
}

#[test]
fn profile_selection_survives_backpressure_and_acknowledgements_do_not_split_it() {
    let bank = RefCell::new(Bank::default());
    let mut link = Link::new(Uart2::new(Sim(&bank)));
    let mut dispatch = bluetooth();
    assert_eq!(
        bank.borrow().writes,
        [
            (AhbClock, 0x140000),
            (UartControl, 0),
            (UartMux, 0x100f00),
            (UartLine, 0x83),
            (UartFraction, 0x10),
            (UartIe, 0),
            (UartData, 26),
            (UartLine, 3),
            (UartAutoBaud, 0),
            (UartHalfDuplex, 0),
            (UartFifo, 7),
            (UartIe, 0),
            (UartControl, 0xc1),
        ]
    );
    let usb = |_| panic!("unexpected USB output");
    assert_eq!(link.poll(&mut dispatch, 0, 0, usb), Transmission::Sent);
    bank.borrow_mut().tx_credit = 1;
    bank.borrow_mut().receive(&[0x5c, 50, 0x8e, 0x5c, 49, 0x8d]);
    link.poll(&mut dispatch, 1, 0, usb);
    assert_eq!(dispatch.status().battery_percent, Some(49));
    assert_eq!(bank.borrow().bytes(UartData), [26, 0xa6]);
    assert_eq!(link.poll(&mut dispatch, 11, 0, usb), Transmission::Busy);
    bank.borrow_mut().tx_credit = 8;
    bank.borrow_mut().receive(&[0x61, 13, 10]);
    link.poll(&mut dispatch, 12, 0, usb);
    assert_eq!(
        bank.borrow().bytes(UartData),
        [26, 0xa6, b'2', 0xd8, 0x61, 13, 10, 0x61, 13, 10]
    );
    assert_eq!(link.poll(&mut dispatch, 22, 0, usb), Transmission::Idle);
}

#[test]
fn overrun_abandons_partial_status_and_accepts_next_frame() {
    let bank = RefCell::new(Bank::default());
    let mut link = Link::new(Uart2::new(Sim(&bank)));
    let mut dispatch = bluetooth();
    bank.borrow_mut().receive(&[0x5b, 0x32]);
    bank.borrow_mut().rx.push_back((0xff, 2));
    bank.borrow_mut().receive(&[0x8d]);
    link.poll(&mut dispatch, 0, 0, |_| false);
    assert_eq!(link.line_errors, 1);
    assert_ne!(dispatch.status().state, State::Connected);
    bank.borrow_mut().receive(&[0x5b, 0x32, 0x8d]);
    link.poll(&mut dispatch, 1, 0, |_| false);
    assert_eq!(dispatch.status().state, State::Connected);
}

#[test]
fn gc9107_both_revisions_windows_pixel_order_and_power() {
    for (revision, madctl) in [(Revision::V1, 0xa8), (Revision::V2, 0x68)] {
        let bank = RefCell::new(Bank::default());
        let mut waits = vec![];
        let mut d = Display::init(Spi0::new(Sim(&bank)), revision, |ms| waits.push(ms)).unwrap();
        assert_eq!(waits, [20, 20, 200, 5, 5, 120, 20]);
        let mut data = vec![
            0xfe, 0xef, 0xb6, 0x19, 0xac, 0xc0, 0xab, 0x0e, 0xa8, 0x19, 0x3a, 5,
        ];
        if revision == Revision::V2 {
            data.push(0x21);
        }
        data.extend([0x11, 0x29, 0x36, madctl]);
        assert_eq!(bank.borrow().bytes(SpiData(sn32f290::SpiBus::Zero)), data);
        assert_eq!(d.draw(255, 0, 2, 1, &[0, 0]), Err(DrawError::Bounds));
        assert_eq!(d.draw(0, 0, 128, 128, &[]), Err(DrawError::PixelCount));
        d.draw(126, 127, 2, 1, &[0xf800, 0x07e0]).unwrap();
        data.extend([
            0x2a, 0, 127, 0, 128, 0x2b, 0, 129, 0, 129, 0x2c, 0xf8, 0, 7, 0xe0,
        ]);
        d.backlight(true);
        d.sleep(true, |ms| waits.push(ms)).unwrap();
        d.sleep(false, |ms| waits.push(ms)).unwrap();
        data.extend([0x28, 0x10, 0x11, 0x29]);
        assert_eq!(&waits[7..], [20, 5, 120, 20]);
        assert_eq!(bank.borrow().bytes(SpiData(sn32f290::SpiBus::Zero)), data);
        assert_eq!(bank.borrow().spi_reads, data.len());
        assert!(
            bank.borrow()
                .writes
                .contains(&(SpiControl(sn32f290::SpiBus::Zero), 0x40701))
        );
        assert!(bank.borrow().writes.contains(&(SpiMux, 0x10003f)));
        assert!(bank.borrow().writes.contains(&(Set(Port::A), 1 << 16)));
    }
}

#[test]
fn failed_display_transfer_deselects_the_panel_with_bounded_wait() {
    let bank = RefCell::new(Bank::default());
    let mut d = Display::init(Spi0::new(Sim(&bank)), Revision::V1, |_| {}).unwrap();
    bank.borrow_mut().stuck_spi = true;
    let start = bank.borrow().spi_polls;
    assert_eq!(d.draw(0, 0, 1, 1, &[0]), Err(DrawError::Timeout));
    assert_eq!(bank.borrow().writes.last(), Some(&(Set(Port::B), 1 << 8)));
    assert_eq!(bank.borrow().spi_polls - start, 257);
}

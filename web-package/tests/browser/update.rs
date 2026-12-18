//! Exercise the real Web Serial stream and SRAM transport against the same
//! in-memory controller as the desktop tests. No browser device API is used.
use super::{
    Job,
    ram::{Ram, Wire},
    serial,
};
use firmware_image::update::device;
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::prelude::*;

// Host-only fault injection and verification helpers are unused here.
#[allow(dead_code)]
mod peer {
    include!("../../../configurator/src/loader_ram_tests.rs");

    thread_local! {
        static MONITOR: std::cell::RefCell<Monitor> = std::cell::RefCell::new(
            boot(original_flash(&synthetic_update().0), Fault::None)
        );
    }

    #[wasm_bindgen::prelude::wasm_bindgen]
    pub fn monitor_packet(data: &[u8]) -> Vec<u8> {
        MONITOR.with_borrow_mut(|m| {
            if m.pending.is_some() {
                assert!(data.len() <= 240);
                complete(m.send(data)).unwrap();
                return Vec::new();
            }
            let cmd = std::str::from_utf8(data).unwrap();
            let size = match data[0] {
                b'V' => return complete(m.version()).unwrap(),
                b'N' | b'h' => 2,
                b'w' => 4,
                b'R' => {
                    let size = hex(cmd.strip_suffix('#').unwrap().split_once(',').unwrap().1);
                    assert!(size <= 240 && !size.is_multiple_of(64));
                    size
                }
                _ => 0,
            };
            let mut out = vec![0; size];
            complete(m.exchange(cmd, &mut out)).unwrap();
            out
        })
    }

    pub fn images() -> (Vec<u8>, Vec<u8>) {
        let (dump, firmware) = synthetic_update();
        (original_flash(&dump), firmware)
    }
    pub fn verify(expected: &[u8], erases: usize) {
        MONITOR.with_borrow(|m| {
            let board = m.board.as_ref().unwrap();
            assert!(board.flash == expected);
            assert_eq!(board.control, 4);
            assert_eq!(board.erases, erases);
            if erases > 0 {
                assert_eq!(board.programs.last(), Some(&(0x4000, 512)));
            }
            assert!(m.pending.is_none());
        });
    }
}

#[derive(Clone)]
pub(super) struct Step {
    restore: bool,
    confirm: bool,
    review: Rc<RefCell<Option<device::Prepared>>>,
    record: Rc<RefCell<Vec<u8>>>,
}

impl Step {
    pub async fn run(self, wire: &mut impl Wire) -> super::Result<String> {
        let mut link = if self.confirm {
            Ram::confirmed(wire)
        } else {
            Ram::new(wire)
        };
        let id = device::identify(&mut link).await.unwrap();
        let plan = if self.restore {
            let record = self.record.borrow().clone();
            device::prepare_recovery(&mut link, id, &record)
                .await
                .unwrap()
        } else {
            device::prepare_auto(&mut link, id, &peer::images().1)
                .await
                .unwrap()
        };
        if self.confirm {
            let reviewed = self.review.take().unwrap();
            assert!(plan.matches_review(id, reviewed.record(), reviewed.snapshot_digest()));
            let saved = self.record.borrow().clone();
            plan.install(&mut link, &saved, |_| {}).await.unwrap();
        } else {
            if !self.restore {
                self.record.replace(plan.record().to_vec());
            }
            assert!(self.review.replace(Some(plan)).is_none());
        }
        Ok(String::new())
    }
}

#[wasm_bindgen]
pub async fn serial_firmware() {
    let (original, firmware) = peer::images();
    let blocks = firmware.len().div_ceil(8192);
    let mut installed = original.clone();
    installed[0x4000..0x4000 + blocks * 8192].fill(0xff);
    installed[0x4000..0x4000 + firmware.len()].copy_from_slice(&firmware);
    let selected = Rc::new(RefCell::new(None));
    let record = Rc::default();
    let review = Rc::default();
    for (restore, confirm, expected, erased) in [
        (false, false, &original, 0),
        (false, true, &installed, blocks),
        (true, false, &installed, blocks),
        (true, true, &original, blocks * 2),
    ] {
        let step = Step {
            restore,
            confirm,
            review: Rc::clone(&review),
            record: Rc::clone(&record),
        };
        let job = Job(selected.clone(), Some(step));
        let previous = selected.take();
        let port = if confirm {
            Some(previous.unwrap())
        } else {
            None
        };
        serial::update(job, port).await.unwrap();
        peer::verify(expected, erased);
    }
}

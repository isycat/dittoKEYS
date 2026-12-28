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

    #[derive(Default)]
    struct Repair {
        persistent: bool,
        adjacent: bool,
        writes: usize,
        checked: bool,
        reread: usize,
    }

    thread_local! {
        static MONITOR: std::cell::RefCell<Monitor> = std::cell::RefCell::new(
            boot(original_flash(&synthetic_update().0), Fault::None)
        );
        static REPAIR: std::cell::RefCell<Repair> = std::cell::RefCell::default();
    }

    const READER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ctrl-read.bin"));

    pub fn corrupt_upload(persistent: bool, adjacent: bool) {
        MONITOR.with_borrow_mut(|m| *m = boot(images().0, Fault::BadHelper));
        REPAIR.with_borrow_mut(|r| {
            *r = Repair {
                persistent,
                adjacent,
                ..Repair::default()
            }
        });
    }

    pub fn verify_repair(persistent: bool, adjacent: bool) {
        REPAIR.with_borrow(|r| {
            assert_eq!(r.writes, 1, "repair only the damaged word once");
            assert!(r.checked, "missing word readback");
            if !persistent {
                assert_eq!(r.reread, READER.len());
            }
        });
        MONITOR.with_borrow(|m| {
            assert!(m.injected);
            assert_eq!(m.transfers.is_empty(), persistent || adjacent);
            assert!(m.board.as_ref().unwrap().programs.is_empty());
        });
        verify(&images().0, 0);
    }

    #[wasm_bindgen::prelude::wasm_bindgen]
    pub fn monitor_packet(data: &[u8]) -> Vec<u8> {
        MONITOR.with_borrow_mut(|m| {
            if m.pending.is_some() {
                assert!(data.len() <= 500 && !data.len().is_multiple_of(64));
                // Split payloads independently of the 61-byte reply fragments.
                // The old first S payload started 12 bytes before a 255-byte
                // pipe boundary. The receiver can also see short USB writes.
                for part in data.chunks(12) {
                    complete(m.send(part)).unwrap();
                }
                return Vec::new();
            }
            let cmd = std::str::from_utf8(data).unwrap();
            let size = match data[0] {
                b'V' => return complete(m.version()).unwrap(),
                b'N' | b'h' => 2,
                b'w' => 4,
                b'R' => {
                    let size = hex(cmd.strip_suffix('#').unwrap().split_once(',').unwrap().1);
                    assert!(size <= 500 && !size.is_multiple_of(64));
                    size
                }
                _ => 0,
            };
            let mut out = vec![0; size];
            complete(m.exchange(cmd, &mut out)).unwrap();
            // BadHelper flips bit zero of the first S payload and traps G.
            // Allow execution only after a word repair and a complete reread.
            if m.fault == Fault::BadHelper && m.injected {
                REPAIR.with_borrow_mut(|r| {
                    if cmd.starts_with('W') {
                        assert!(cmd.starts_with("W20018000,"));
                        assert_eq!(m.bytes(RAM, 4), &READER[..4]);
                        r.writes += 1;
                        if r.persistent {
                            m.bytes(RAM, 1)[0] ^= 1;
                        }
                    } else if cmd == "w20018000,#" && r.writes > 0 {
                        assert_eq!(out == READER[..4], !r.persistent);
                        r.checked = true;
                        if r.adjacent {
                            // The repaired word passed. Only a complete reread
                            // can catch a different error in the last packet.
                            m.bytes(RAM + READER.len() - 1, 1)[0] ^= 1;
                        }
                    } else if data[0] == b'R' && r.checked {
                        assert!(!r.persistent);
                        assert_eq!(hex(&cmd[1..9]), RAM + r.reread);
                        let last = r.reread + size == READER.len();
                        assert_eq!(out != READER[r.reread..r.reread + size], last && r.adjacent);
                        r.reread += size;
                        if last && !r.adjacent {
                            m.fault = Fault::None;
                        }
                    }
                });
            }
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
                .map_err(|e| e.to_string())?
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
pub async fn serial_helper_review(persistent: bool, adjacent: bool) {
    peer::corrupt_upload(persistent, adjacent);
    let step = Step {
        restore: false,
        confirm: false,
        review: Rc::default(),
        record: Rc::default(),
    };
    let result = serial::update(Job(Rc::default(), Some(step)), None).await;
    if persistent || adjacent {
        assert!(result.unwrap_err().starts_with("Update helper:"));
    } else {
        result.unwrap();
    }
    peer::verify_repair(persistent, adjacent);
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

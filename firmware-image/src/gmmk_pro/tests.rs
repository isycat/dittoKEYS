extern crate std;
use super::*;
use core::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

fn ready<T>(f: impl Future<Output = T>) -> T {
    let Poll::Ready(value) = pin!(f).poll(&mut Context::from_waker(Waker::noop())) else {
        panic!("fake transport must complete synchronously")
    };
    value
}

fn interface() -> Interface<'static> {
    Interface {
        usb_id: (0x0483, 0xdf11),
        class: [0xfe, 1, 2],
        alternate: 0,
        name: "@Internal Flash  /0x08000000/128*002Kg",
        functional: &[9, 0x21, 0x0b, 0xff, 0, 0, 8, 0x1a, 1],
    }
}

struct Fake {
    flash: Vec<u8>,
    state: u8,
    status: u8,
    short: Option<(u16, u8)>,
    stuck: bool,
    waited: u32,
    blocks: u16,
}

impl Fake {
    fn new() -> Self {
        Self {
            flash: (0..61440).map(|i| (i / 1024) as u8).collect(),
            state: 2,
            status: 0,
            short: None,
            stuck: false,
            waited: 0,
            blocks: 0,
        }
    }
}

impl Control for Fake {
    async fn input(&mut self, request: u8, value: u16, data: &mut [u8]) -> Result<usize, Error> {
        match (request, value) {
            (5, 0) => data.copy_from_slice(&[self.state]),
            (3, 0) => {
                self.state = match self.state {
                    3 => 4,
                    4 if self.stuck => 4,
                    4 => 5,
                    _ => panic!("unsolicited status"),
                };
                data.copy_from_slice(&[self.status, 3, 0, 0, self.state, 0]);
            }
            (2, n) => {
                assert!(matches!(self.state, 2 | 9));
                assert_eq!(n, self.blocks + 2);
                let offset = self.blocks as usize * data.len();
                self.blocks += 1;
                data.copy_from_slice(&self.flash[offset..offset + data.len()]);
                self.state = 9;
                if let Some((block, next)) = self.short
                    && self.blocks == block
                {
                    self.state = next;
                    return Ok(data.len() - 1);
                }
            }
            _ => panic!("unexpected DFU request"),
        }
        Ok(data.len())
    }

    async fn output(&mut self, request: u8, value: u16, data: &[u8]) -> Result<usize, Error> {
        // No erase, program, leave, unprotect or option-byte commands.
        match (request, value, data, self.state) {
            (1, 0, [0x21, 0, 0, 0, 8], 2) => {
                self.blocks = 0;
                self.state = 3;
            }
            (6, 0, [], 5 | 9) => self.state = 2,
            _ => panic!("unapproved host request"),
        }
        Ok(data.len())
    }

    async fn wait_ms(&mut self, ms: u32) {
        self.waited += ms;
    }
}

#[test]
fn upload_uses_fixed_offsets_and_returns_to_idle() {
    for size in [1024, 2048] {
        let mut peer = Fake::new();
        let mut out = vec![0; peer.flash.len()];
        ready(upload(&mut peer, size, &mut out)).unwrap();
        assert_eq!(out, peer.flash);
        assert_eq!(peer.state, 2);
        assert_eq!(peer.waited, 3);
    }
}

#[test]
fn rejects_pending_download_and_protection() {
    let mut bytes = [0; 2048];
    for st in [0, 1, 3, 4, 5, 6, 7, 8, 9, 10, 255] {
        let mut peer = Fake::new();
        peer.state = st;
        assert_eq!(
            ready(upload(&mut peer, 2048, &mut bytes)),
            Err(Error::State(st))
        );
        assert_eq!(peer.state, st);
    }
    let mut peer = Fake::new();
    peer.status = 11;
    assert_eq!(
        ready(upload(&mut peer, 2048, &mut bytes)),
        Err(Error::Status(11))
    );
    assert_eq!(peer.blocks, 0);
    let mut peer = Fake::new();
    peer.stuck = true;
    assert_eq!(
        ready(upload(&mut peer, 2048, &mut bytes)),
        Err(Error::Timeout)
    );
    assert_eq!(peer.blocks, 0);
}

#[test]
fn short_upload_is_retryable_without_disturbing_other_states() {
    for next in [2, 3, 5, 9, 10] {
        let mut peer = Fake::new();
        let mut bytes = [0; 6144];
        peer.short = Some((2, next));
        assert_eq!(
            ready(upload(&mut peer, 2048, &mut bytes)),
            Err(Error::ShortReply)
        );
        assert_eq!(peer.blocks, 2);
        if matches!(next, 2 | 9) {
            assert_eq!(peer.state, 2);
            peer.short = None;
            ready(upload(&mut peer, 2048, &mut bytes)).unwrap();
            assert_eq!(bytes, peer.flash[..bytes.len()]);
        } else {
            assert_eq!(peer.state, next);
        }
    }
}

#[test]
fn reject_shared_id_without_the_correct_interface() {
    for i in [
        Interface {
            usb_id: (0x342d, 0xdfa0),
            ..interface()
        },
        Interface {
            class: [0xfe, 1, 1],
            ..interface()
        },
        Interface {
            name: "@Option Bytes /0x1ffff800/01*016 e",
            ..interface()
        },
        Interface {
            name: "@Internal Flash /0x08000000/128*002Kg/0x1ffff800/01*016 e",
            ..interface()
        },
        Interface {
            alternate: 1,
            ..interface()
        },
        Interface {
            functional: &[9, 0x21, 0x0b, 0xff, 0, 0, 0, 0x1a, 1],
            ..interface()
        },
    ] {
        assert_eq!(i.transfer(), Err(Error::Interface));
    }
    assert_eq!(interface().transfer(), Ok(2048));
    assert_eq!(rev1_ansi(&[0; 57692]), Err(Error::UnknownImage));
}

#[test]
#[ignore = "requires the five owner builds in DITTOKEYS_GMMK"]
fn original_firmware_and_both_revisions() {
    let root = std::path::PathBuf::from(std::env::var_os("DITTOKEYS_GMMK").unwrap());
    for (name, id) in [
        ("rev1_ansi_isycat", Rev1Ansi),
        ("rev1_ansi_isycat_emdash", Rev1AnsiEmDash),
        ("rev1_iso_isycat", Rev1Iso),
        ("rev2_ansi_isycat", Rev2Ansi),
        ("rev2_iso_isycat", Rev2Iso),
    ] {
        let mut bytes = std::fs::read(root.join(std::format!("gmmk_pro_{name}.bin"))).unwrap();
        assert_eq!(reference(&bytes), Some(id), "{name}");
        let mut peer = Fake::new();
        if matches!(id, Rev1Ansi | Rev1AnsiEmDash) {
            let n = bytes.len();
            peer.flash[..n].copy_from_slice(&bytes);
            let read = ready(verify_installed(&mut peer, &interface(), &bytes)).unwrap();
            assert_eq!(read, peer.flash[..n.next_multiple_of(2048)]);
            peer.flash[n - 1] ^= 1;
            assert_eq!(
                ready(verify_installed(&mut peer, &interface(), &bytes)),
                Err(Error::Mismatch(n - 1))
            );
        } else {
            assert_eq!(
                ready(verify_installed(&mut peer, &interface(), &bytes)),
                Err(Error::WrongBoard)
            );
            assert_eq!(peer.blocks, 0);
        }
        bytes[512] ^= 1;
        assert_eq!(reference(&bytes), None);
    }
}

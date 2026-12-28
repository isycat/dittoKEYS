//! Run the real connection owner and firmware protocol through WebHID.
//! Only editor state, USB transport and nonvolatile storage are in memory.
use crate::{Packet, Result, connection};
use isycat::{
    Config, Text,
    protocol::{Session, Status},
};
use std::{cell::RefCell, sync::Arc};
use wasm_bindgen::prelude::*;

#[derive(Default)]
pub(crate) struct Editor {
    pub files: Files,
    pub live: connection::Live,
    pub busy: bool,
    pub identity: String,
    pub saved: Arc<Config>,
    pub config: Arc<Config>,
    pub link: Option<connection::Link>,
    pub request_read: bool,
    pub connected: bool,
    pub telemetry: connection::Telemetry,
    pub locks: u8,
    pub voltage: u16,
    pub status: String,
}

#[derive(Default)]
pub(crate) struct Files;
impl Files {
    pub fn loader_running(&self) -> bool {
        false
    }
}

#[derive(Default)]
struct Peer {
    session: Session,
    config: Config,
    durable: Option<Vec<u8>>,
    saves: usize,
    read_only: bool,
    fail: bool,
}

thread_local! {
    static EDITOR: RefCell<Option<Editor>> = RefCell::new(Some(Editor::default()));
    static PEER: RefCell<Peer> = RefCell::default();
}

#[derive(Clone, Copy)]
pub(crate) struct Ui;
impl Ui {
    pub fn with<T>(&self, f: impl FnOnce(&Editor) -> T) -> T {
        self.try_with(f).expect("editor closed")
    }
    pub fn with_mut<T>(&self, f: impl FnOnce(&mut Editor) -> T) -> T {
        self.try_with_mut(f).expect("editor closed")
    }
    pub fn try_with<T>(&self, f: impl FnOnce(&Editor) -> T) -> Option<T> {
        EDITOR.with_borrow(|editor| editor.as_ref().map(f))
    }
    pub fn try_with_mut<T>(&self, f: impl FnOnce(&mut Editor) -> T) -> Option<T> {
        EDITOR.with_borrow_mut(|editor| editor.as_mut().map(f))
    }
}

#[wasm_bindgen]
pub fn native_reply(bytes: &[u8]) -> Vec<u8> {
    let mut p: Packet = bytes.try_into().unwrap();
    PEER.with_borrow_mut(|peer| {
        let status = Status {
            locks: 4,
            millivolts: 5010,
            adc: 1234,
            game: peer.config.game.active,
            flags: if peer.read_only { 16 } else { 0 },
            ..Status::default()
        };
        let before = peer.saves;
        let changed = peer
            .session
            .request(&mut peer.config, &mut p, status, |data| {
                assert_eq!(bytes[0], 0xd5);
                assert_eq!(bytes[6], 1);
                assert!(!peer.read_only);
                if peer.fail {
                    return false;
                }
                peer.durable = Some(data.to_vec());
                peer.saves += 1;
                true
            });
        if bytes[0] == 0xd8 {
            assert!(changed);
            assert_eq!(before, peer.saves);
            // Advance the stroke while the first acknowledgement is still
            // in flight. Its reply must not replace the next two samples.
            Ui.with_mut(|e| {
                if e.config.paint[2] != Some([50, 210, 180]) {
                    for index in 1..=2 {
                        Arc::make_mut(&mut e.config).paint[index] = Some([50, 210, 180]);
                        e.live.edited();
                    }
                }
            });
        } else {
            assert_eq!(changed, before != peer.saves);
        }
    });
    p.to_vec()
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn log_error(message: &str);
    fn begin_session(mode: &str);
    async fn session_closed();
}

async fn transact(apply: Option<Config>) -> Result<Config> {
    let (tx, rx) = futures_channel::oneshot::channel();
    connection::start(Ui, apply, move |r| {
        let _ = tx.send(r);
    });
    accept(rx.await.unwrap()?)
}

fn accept(read: connection::Read) -> Result<Config> {
    assert_eq!((read.snapshot.1, read.snapshot.2), (4, 5010));
    assert_eq!(read.device.keys, 87);
    assert_eq!(read.device.vid, isycat::board::VID);
    assert_eq!(read.device.pid, isycat::board::PID);
    Ui.with_mut(|e| {
        assert_eq!(e.link.is_none(), read.link.is_some());
        if read.link.is_some() {
            e.link = read.link;
            e.identity = read.identity;
        }
        e.saved = Arc::new(read.snapshot.0.clone());
        e.config = e.saved.clone();
        e.connected = true;
    });
    Ok(read.snapshot.0)
}

async fn disconnect() {
    // Drop the link and keep the old editor unavailable until the WebHID
    // session has shut down. Late callbacks must not edit the next session.
    EDITOR.with_borrow_mut(|editor| *editor = None);
    session_closed().await;
    EDITOR.with_borrow_mut(|editor| *editor = Some(Editor::default()));
    // Simulate power loss. Keep only the bytes the firmware persisted.
    PEER.with_borrow_mut(|p| {
        *p = Peer {
            config: p
                .durable
                .as_deref()
                .map(|b| Config::decode(b).unwrap())
                .unwrap_or_default(),
            durable: p.durable.take(),
            saves: p.saves,
            ..Default::default()
        };
    });
}

#[wasm_bindgen]
pub async fn session_exercise() {
    std::panic::set_hook(Box::new(|message| log_error(&message.to_string())));
    let mut edit = Config::default();
    edit.map.keys[0].swap(1, 2);
    edit.texts[6] = Text::new("Hej åäö", "ÅÄÖ").unwrap();
    assert!(edit.macros.replace(0, b"offline"));
    edit.power_limit = !edit.power_limit;
    edit.game.follow = false;
    edit.game.active = true;
    let committed = edit.encode().unwrap();
    assert_ne!(committed, Config::default().encode().unwrap());
    assert!(
        transact(Some(edit.clone()))
            .await
            .unwrap_err()
            .contains("Read the keyboard")
    );
    begin_session("commit");
    assert_eq!(
        transact(None).await.unwrap().encode(),
        Config::default().encode()
    );
    let saved = transact(Some(edit.clone())).await.unwrap();
    assert_eq!(saved.encode().unwrap(), committed);
    assert!(saved.game.active);
    let paired = Ui.with(|e| e.identity.clone());
    disconnect().await;

    // Reconnect through only the existing grant, with no user activation.
    // The JS peer asserts a full read with zero writes or chooser invocations.
    begin_session("resume");
    let current = connection::available().await.unwrap();
    assert_eq!(current, paired);
    let (tx, rx) = futures_channel::oneshot::channel();
    connection::reconnect(Ui, paired, move |result| {
        let _ = tx.send(result);
    });
    let restored = accept(rx.await.unwrap().unwrap()).unwrap();
    assert_eq!(restored.encode().unwrap(), committed);
    disconnect().await;

    // Close after queuing Apply but before the HID worker reads the saved
    // settings. Without that baseline it must discard the request entirely.
    begin_session("close-before-apply");
    let mut pending = transact(None).await.unwrap();
    pending.nkro = !pending.nkro;
    let (tx, rx) = futures_channel::oneshot::channel();
    connection::start(Ui, Some(pending), move |result| {
        let _ = tx.send(result);
    });
    disconnect().await;
    assert!(rx.await.is_err(), "callback ran after the editor closed");
    PEER.with_borrow(|p| {
        assert_eq!(p.saves, 1);
        assert_eq!(p.config.encode().unwrap(), committed);
    });

    begin_session("live");
    let mut next = transact(None).await.unwrap();
    next.paint[1] = Some([50, 210, 180]);
    next.edge_paint[0] = isycat::EdgePaint::Palette(2);
    next.edge_paint[31] = isycat::EdgePaint::Custom([43, 199, 205]);
    Ui.with_mut(|e| {
        e.config = Arc::new(next.clone());
        e.live.edited();
        assert!(e.live.active());
    });
    next.paint[2] = Some([50, 210, 180]);
    for _ in 0..100 {
        if !Ui.with(|e| e.live.active()) {
            break;
        }
        crate::hid::delay(16).await;
    }
    Ui.with(|e| {
        assert!(e.connected && !e.live.active());
        assert_eq!(*e.saved, next);
    });
    PEER.with_borrow(|p| assert_eq!(p.config, next));
    disconnect().await;

    for (mode, reason) in [
        ("via", "VIA-only"),
        ("layout", "layout does not match"),
        ("version", "protocol or layout"),
    ] {
        begin_session(mode);
        assert!(transact(None).await.unwrap_err().contains(reason));
        disconnect().await;
    }

    for (mode, reason) in [
        ("stale", "Settings changed"),
        ("read-only", "read-only"),
        ("invalid", "available space for text, macros and underglow"),
        ("failed-save", "Storage unavailable"),
        ("interruption", "Unable to reach"),
        ("changed-layout", "layout does not match"),
    ] {
        begin_session(mode);
        let mut next = transact(None).await.unwrap();
        assert_eq!(next.encode().unwrap(), committed);
        next.nkro = !next.nkro;
        match mode {
            "stale" => PEER.with_borrow_mut(|p| p.config.power_limit = !p.config.power_limit),
            "read-only" => PEER.with_borrow_mut(|p| p.read_only = true),
            "failed-save" => PEER.with_borrow_mut(|p| p.fail = true),
            "invalid" => next.texts[6] = Text::new(&"a".repeat(255), &"b".repeat(255)).unwrap(),
            _ => {}
        }
        let failure = transact(Some(next)).await.unwrap_err();
        assert!(failure.contains(reason), "{mode}: {failure}");
        disconnect().await;
        PEER.with_borrow(|p| {
            assert_eq!(p.saves, 1);
            assert_eq!(p.durable.as_deref().unwrap(), committed);
        });
    }
    // A bad reply can follow an actual commit. The editor must keep its
    // previous baseline until a fresh connection gets the correct bytes.
    begin_session("bad-readback");
    let mut next = transact(None).await.unwrap();
    next.nkro = !next.nkro;
    let latest = next.encode().unwrap();
    assert_ne!(latest, committed);
    let error = transact(Some(next)).await.unwrap_err();
    assert!(error.contains("Readback checksum mismatch"));
    Ui.with(|e| assert_eq!(e.saved.encode().unwrap(), committed));
    disconnect().await;
    begin_session("restart");
    assert_eq!(transact(None).await.unwrap().encode().unwrap(), latest);
    PEER.with_borrow(|p| assert_eq!(p.saves, 2));
    disconnect().await;

    begin_session("legacy");
    let mut last = transact(None).await.unwrap();
    for level in [15, 20, 45, 80] {
        last.light.hsv[2] = level;
        Ui.with_mut(|e| {
            e.config = Arc::new(last.clone());
            e.live.edited();
        });
        crate::hid::delay(32).await;
        PEER.with_borrow(|p| assert_eq!(p.saves, 2));
    }
    for _ in 0..150 {
        if !Ui.with(|e| e.live.active()) {
            break;
        }
        crate::hid::delay(16).await;
    }
    Ui.with(|e| assert!(e.connected && !e.live.active() && *e.saved == last));
    disconnect().await;
    PEER.with_borrow(|p| {
        assert_eq!(p.saves, 3);
        assert_eq!(p.config.encode(), last.encode());
    });
}

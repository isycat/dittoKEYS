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
struct Peer {
    session: Session,
    config: Config,
    durable: Option<Vec<u8>>,
    saves: usize,
    read_only: bool,
    fail: bool,
}

thread_local! {
    static EDITOR: RefCell<Editor> = RefCell::default();
    static PEER: RefCell<Peer> = RefCell::default();
}

#[derive(Clone, Copy)]
pub(crate) struct Ui;
impl Ui {
    pub fn with<T>(&self, f: impl FnOnce(&Editor) -> T) -> T {
        EDITOR.with_borrow(f)
    }
    pub fn with_mut<T>(&self, f: impl FnOnce(&mut Editor) -> T) -> T {
        EDITOR.with_borrow_mut(f)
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
        assert_eq!(changed, before != peer.saves);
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
    let read = rx.await.unwrap()?;
    assert_eq!((read.snapshot.1, read.snapshot.2), (4, 5010));
    assert_eq!(read.device.keys, 87);
    assert_eq!(read.device.vid, isycat::board::VID);
    assert_eq!(read.device.pid, isycat::board::PID);
    Ui.with_mut(|e| {
        assert_eq!(e.link.is_none(), read.link.is_some());
        if read.link.is_some() {
            e.link = read.link;
        }
        e.saved = Arc::new(read.snapshot.0.clone());
        e.config = e.saved.clone();
        e.connected = true;
    });
    Ok(read.snapshot.0)
}

async fn disconnect() {
    Ui.with_mut(|e| *e = Editor::default());
    session_closed().await;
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
        ("invalid", "exceed keyboard capacity"),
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
}

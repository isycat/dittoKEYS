use isycat::{
    Config, SIZE, VERSION,
    protocol::{CHUNK, SIGNATURE, digest},
};
type Packet = [u8; 32];
const RAW_USAGE_PAGE: u16 = 0xff60;
const RAW_USAGE: u16 = 0x61;
type Result<T> = std::result::Result<T, String>;
type Snapshot = (Config, u8, u16);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Telemetry {
    pub adc: u16,
    pub extra: bool,
    pub limited: bool,
    pub recovering: bool,
    pub debug: bool,
    pub read_only: bool,
    pub save_failed: bool,
    pub pending: bool,
}
trait Transport {
    async fn exchange(&mut self, packet: Packet) -> Result<Packet>;
}
async fn documents(link: &mut impl Transport) -> Result<[String; 5]> {
    status(link, 0xd0).await?;
    let mut request = [0; 32];
    request[0] = 0xd7;
    let manifest = link.exchange(request).await?;
    if manifest[..2] != [0xd7, 5] {
        return Err("Missing keyboard description index.".into());
    }
    let mut docs = std::array::from_fn(|_| String::new());
    for (i, meta) in manifest[2..].chunks_exact(6).enumerate() {
        let len = u16::from_le_bytes([meta[0], meta[1]]) as usize;
        if len == 0 {
            return Err("Empty keyboard description.".into());
        }
        // A matching bundled document saves hundreds of round trips on USB.
        if let Some(local) = isycat::descriptor(i as u8)
            && local.len() == len
            && digest(local.as_bytes()).to_le_bytes() == meta[2..]
        {
            docs[i] = local.to_owned();
            continue;
        }
        let mut bytes = Vec::with_capacity(len);
        while bytes.len() < len {
            let mut p = [0; 32];
            p[0] = 0xd1;
            p[1] = i as u8;
            p[2..4].copy_from_slice(&(bytes.len() as u16).to_be_bytes());
            let reply = link.exchange(p).await?;
            let size = usize::from(reply[4]);
            if reply[..4] != p[..4] || !(1..=27).contains(&size) || bytes.len() + size > len {
                return Err("Invalid keyboard description chunk.".into());
            }
            bytes.extend_from_slice(&reply[5..5 + size]);
        }
        if digest(&bytes).to_le_bytes() != meta[2..] {
            return Err("Keyboard description checksum mismatch.".into());
        }
        docs[i] =
            String::from_utf8(bytes).map_err(|_| "Keyboard description contains invalid UTF-8.")?;
    }
    Ok(docs)
}
async fn status(link: &mut impl Transport, command: u8) -> Result<(u8, u16, bool, u8, Telemetry)> {
    let mut request = [0; 32];
    request[0] = command;
    let hello = link.exchange(request).await?;
    if hello[0] == 0xff && command == 0xd0 {
        return Err(
            "The keyboard rejected the dittoKEYS handshake. Use VIA for VIA-only firmware, or connect a keyboard with native HID enabled.".into()
        );
    }
    if hello[0] != command
        || &hello[1..13] != SIGNATURE
        || hello[13] != VERSION
        || hello[18..20] != (SIZE as u16).to_le_bytes()
        || hello[20..24] != isycat::protocol::LAYOUT_ID.to_le_bytes()
    {
        return Err(
            "The keyboard's dittoKEYS protocol or layout does not match this configurator.".into(),
        );
    }
    Ok((
        hello[14],
        u16::from_le_bytes([hello[15], hello[16]]),
        hello[17] != 0,
        hello[28],
        Telemetry {
            adc: u16::from_le_bytes([hello[29], hello[30]]),
            extra: hello[31] & 1 != 0,
            limited: hello[31] & 2 != 0,
            recovering: hello[31] & 4 != 0,
            debug: hello[31] & 8 != 0,
            read_only: hello[31] & 16 != 0,
            save_failed: hello[31] & 32 != 0,
            pending: hello[31] & 64 != 0,
        },
    ))
}
async fn transfer(
    link: &mut impl Transport,
    apply: Option<Config>,
    expected: Option<u32>,
) -> Result<Snapshot> {
    let (_, _, _, features, info) = status(link, 0xd0).await?;
    if apply.is_some() && info.read_only {
        return Err("Settings storage is read-only. No changes were sent.".into());
    }
    if apply.is_some() && (features & 3 != 3 || expected.is_none()) {
        return Err(
            "The keyboard cannot verify this edit against the last read. No changes were sent."
                .into(),
        );
    }
    let mut payload = [0; SIZE];
    for write in [true, false] {
        if write {
            let Some(config) = apply.as_ref() else {
                continue;
            };
            payload = config
                .encode()
                .ok_or("Text or timing settings exceed keyboard capacity.")?;
        }
        let mut start = [0; 32];
        start[0] = 0xd2;
        start[1] = write as u8;
        start[2..14].copy_from_slice(SIGNATURE);
        let reply = link.exchange(start).await?;
        if reply[..2] != start[..2] {
            return Err("Keyboard refused the transfer.".into());
        }
        for (i, chunk) in payload.chunks_mut(CHUNK).enumerate() {
            let mut p = [0; 32];
            p[0] = if write { 0xd4 } else { 0xd3 };
            p[1..3].copy_from_slice(&((i * CHUNK) as u16).to_le_bytes());
            p[3] = chunk.len() as u8;
            if write {
                p[4..4 + chunk.len()].copy_from_slice(chunk)
            }
            let r = link.exchange(p).await?;
            if r[..4] != p[..4] || (write && r != p) {
                return Err("The keyboard returned an out-of-order report.".into());
            }
            if !write {
                chunk.copy_from_slice(&r[4..4 + chunk.len()])
            }
        }
        let hash = digest(&payload).to_le_bytes();
        if write {
            let mut p = [0; 32];
            p[0] = 0xd5;
            p[1..5].copy_from_slice(&hash);
            p[6] = 1;
            p[7..11].copy_from_slice(&expected.unwrap().to_le_bytes());
            if let Some(c) = &apply
                && !c.game.follow
            {
                p[5] = 1 + u8::from(c.game.active);
            }
            let response = link.exchange(p).await?;
            if response[0] == 0xfd {
                return Err(
                    "Settings changed on the keyboard. Export your edits before reading again."
                        .into(),
                );
            }
            if response[0] == 0xfe {
                return Err("Storage unavailable. Existing settings were kept.".into());
            }
            if response != p {
                return Err("Keyboard rejected the settings.".into());
            }
        } else if hash != reply[2..6] {
            return Err("Readback checksum mismatch.".into());
        }
    }
    if let Some(config) = apply
        && config.encode() != Some(payload)
    {
        return Err("The keyboard readback differs from the requested settings.".into());
    }
    let mut c = Config::decode(&payload).ok_or("Unsupported keyboard configuration.")?;
    let (locks, voltage, game, _, _) = status(link, 0xd6).await?;
    c.game.active = game;
    Ok((c, locks, voltage))
}
pub struct Read {
    pub snapshot: Snapshot,
    pub device: std::sync::Arc<crate::descriptor::Device>,
    pub link: Option<Link>,
}
type Callback = Box<dyn FnOnce(Result<Read>) + Send>;
type Request = (Option<Box<Config>>, Callback);
#[derive(Clone)]
pub struct Link(std::sync::mpsc::Sender<Request>);

/// One owner per HID interface. Serialize telemetry and snapshot traffic so a
/// reply cannot be consumed by the wrong reader, including on WebHID.
async fn serve(ui: crate::Ui, mut transport: impl Transport, first: Request) {
    use std::sync::{Arc, mpsc};
    let device = match documents(&mut transport)
        .await
        .and_then(|docs| crate::descriptor::Device::parse(&docs))
    {
        Ok(d) => Arc::new(d),
        Err(reason) => {
            first.1(Err(reason));
            return;
        }
    };
    let (tx, rx) = mpsc::channel::<Request>();
    // Install the descriptor and sender only when the matching snapshot has
    // been accepted. A failed read must leave the previous draft interpretable.
    let mut new_link = Some(Link(tx));
    let mut request = Some(first);
    let mut previous = None;
    loop {
        if let Some((apply, done)) = request.take() {
            let expected = apply
                .as_ref()
                .and_then(|_| ui.with(|e| e.saved.encode().map(|bytes| digest(&bytes))));
            let snapshot = match transfer(&mut transport, apply.map(|value| *value), expected).await
            {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    done(Err(error));
                    return;
                }
            };
            previous = None;
            done(Ok(Read {
                snapshot,
                device: device.clone(),
                link: new_link.take(),
            }));
        }
        #[cfg(not(target_family = "wasm"))]
        match rx.recv_timeout(std::time::Duration::from_millis(250)) {
            Ok(msg) => {
                request = Some(msg);
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        #[cfg(target_family = "wasm")]
        {
            web::delay().await;
            match rx.try_recv() {
                Ok(msg) => {
                    request = Some(msg);
                    continue;
                }
                Err(mpsc::TryRecvError::Disconnected) => return,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        match status(&mut transport, 0xd6)
            .await
            .map(|(locks, mv, game, _, info)| (locks, mv, game, info))
        {
            Ok(current) if previous != Some(current) => {
                previous = Some(current);
                let (locks, mv, active, info) = current;
                ui.with_mut(|e| {
                    e.telemetry = info;
                    e.locks = locks;
                    e.voltage = mv;
                    if e.config.game.active == e.saved.game.active {
                        Arc::make_mut(&mut e.config).game.active = active;
                    }
                    Arc::make_mut(&mut e.saved).game.active = active;
                })
            }
            Ok(_) => {}
            Err(reason) => {
                ui.with_mut(|e| {
                    e.link = None;
                    e.connected = false;
                    e.status = reason.clone();
                });
                while let Ok((_, done)) = rx.try_recv() {
                    done(Err(reason.clone()))
                }
                return;
            }
        }
    }
}
pub fn start(
    ui: crate::Ui,
    apply: Option<Config>,
    complete: impl FnOnce(Result<Read>) + Send + 'static,
) {
    // The user has already answered the unsent-edits prompt. Do not
    // leave Connect disabled when a chooser or read fails.
    if ui.with(|e| e.request_read) {
        ui.with_mut(|e| e.request_read = false);
    }
    let first: Request = (apply.map(Box::new), Box::new(complete));
    let link = ui.with(|e| e.link.clone());
    if let Some(link) = link {
        if let Err(mpsc_error) = link.0.send(first) {
            let (_, done) = mpsc_error.0;
            done(Err("Keyboard disconnected. Connect again.".into()));
        }
        return;
    }
    if first.0.is_some() {
        first.1(Err("Read the keyboard before applying edits.".into()));
        return;
    }
    #[cfg(not(target_family = "wasm"))]
    std::thread::spawn(move || match desktop::open() {
        Ok(device) => pollster::block_on(serve(ui, device, first)),
        Err(error) => first.1(Err(error)),
    });
    #[cfg(target_family = "wasm")]
    {
        // Invoke the chooser in the Connect click, before yielding to the
        // executor. Opening and reading can wait for the user's permission.
        let selection = match web::request() {
            Ok(selection) => selection,
            Err(error) => return first.1(Err(error)),
        };
        ui.with_mut(|e| {
            e.status = "Choose your Drop CTRL in the browser and select Connect.".into()
        });
        wasm_bindgen_futures::spawn_local(async move {
            match web::open(selection).await {
                Ok(mut device) => {
                    ui.with_mut(|e| e.status = "Reading keyboard…".into());
                    serve(ui, &mut device, first).await;
                    device.close().await;
                }
                Err(error) => first.1(Err(error)),
            }
        });
    }
}
#[cfg(not(target_family = "wasm"))]
mod desktop {
    use super::*;
    use hidapi::{HidApi, HidDevice};
    pub fn open() -> Result<HidDevice> {
        let api = HidApi::new().map_err(|e| e.to_string())?;
        let mut matches = api.device_list().filter(|d| {
            d.vendor_id() == isycat::board::VID
                && d.product_id() == isycat::board::PID
                && d.usage_page() == RAW_USAGE_PAGE
                && d.usage() == RAW_USAGE
        });
        let info = matches
            .next()
            .ok_or("No Drop CTRL configuration interface found.")?;
        if matches.next().is_some() {
            return Err("Multiple CTRL keyboards detected. Connect one at a time.".into());
        }
        info.open_device(&api).map_err(|e| e.to_string())
    }
    impl Transport for HidDevice {
        async fn exchange(&mut self, p: Packet) -> Result<Packet> {
            let mut b = [0; 33];
            b[1..].copy_from_slice(&p);
            if self.write(&b).map_err(|e| e.to_string())? != 33 {
                return Err("Incomplete HID write.".into());
            }
            let mut r = [0; 32];
            if self.read_timeout(&mut r, 1500).map_err(|e| e.to_string())? != 32 {
                return Err("Keyboard did not return a full report.".into());
            }
            Ok(r)
        }
    }
}
#[cfg(target_family = "wasm")]
#[path = "web_hid.rs"]
mod web;

#[cfg(test)]
mod tests {
    use super::*;
    use isycat::protocol::{Session, Status};
    #[derive(Default)]
    struct Sim {
        session: Session,
        config: Config,
        writes: usize,
        flags: u8,
        refuse_save: bool,
    }
    impl Transport for Sim {
        async fn exchange(&mut self, mut p: Packet) -> Result<Packet> {
            self.session.request(
                &mut self.config,
                &mut p,
                Status {
                    locks: 4,
                    millivolts: 5010,
                    adc: 2505,
                    flags: self.flags,
                    game: false,
                    ..Status::default()
                },
                |_| {
                    self.writes += 1;
                    !self.refuse_save
                },
            );
            Ok(p)
        }
    }
    #[test]
    fn fetches_only_changed_documents_and_decodes_split_utf8() {
        struct Custom {
            chunks: usize,
            corrupt: bool,
        }
        const CUSTOM: &str = "---\n# 01234567890123456789å\n...\n";
        impl Transport for Custom {
            async fn exchange(&mut self, mut p: Packet) -> Result<Packet> {
                if p[0] == 0xd1 {
                    assert_eq!(p[1], 4);
                    let start = u16::from_be_bytes([p[2], p[3]]) as usize;
                    let data = &CUSTOM.as_bytes()[start..];
                    let n = data.len().min(27);
                    p[4] = n as u8;
                    p[5..5 + n].copy_from_slice(&data[..n]);
                    if self.corrupt {
                        p[5] ^= 1;
                    }
                    self.chunks += 1;
                    return Ok(p);
                }
                let mut reply = Sim::default().exchange(p).await?;
                if p[0] == 0xd7 {
                    reply[26..28].copy_from_slice(&(CUSTOM.len() as u16).to_le_bytes());
                    reply[28..32].copy_from_slice(&digest(CUSTOM.as_bytes()).to_le_bytes());
                }
                Ok(reply)
            }
        }
        let mut link = Custom {
            chunks: 0,
            corrupt: false,
        };
        let result = pollster::block_on(documents(&mut link)).unwrap();
        assert_eq!(result[4], CUSTOM);
        assert_eq!(link.chunks, 2);
        link.corrupt = true;
        assert!(pollster::block_on(documents(&mut link)).is_err());
    }
    #[test]
    fn via_only_interface_stops_at_native_handshake() {
        struct ViaOnly;
        impl Transport for ViaOnly {
            async fn exchange(&mut self, mut p: Packet) -> Result<Packet> {
                assert_eq!(p[0], 0xd0, "attempted a transfer on VIA-only firmware");
                p[0] = 0xff;
                Ok(p)
            }
        }
        let err = pollster::block_on(documents(&mut ViaOnly)).unwrap_err();
        assert!(err.contains("VIA-only"));
        let result = pollster::block_on(transfer(&mut ViaOnly, Some(Config::default()), Some(1)));
        assert!(result.unwrap_err().contains("VIA-only"));
    }

    #[test]
    fn refuses_writes_to_other_layouts() {
        struct Mismatch;
        impl Transport for Mismatch {
            async fn exchange(&mut self, p: Packet) -> Result<Packet> {
                assert_eq!(p[0], 0xd0);
                let mut reply = Sim::default().exchange(p).await?;
                reply[20] ^= 1;
                Ok(reply)
            }
        }
        assert!(
            pollster::block_on(transfer(&mut Mismatch, Some(Config::default()), Some(1))).is_err()
        );
    }
    #[test]
    fn telemetry_and_save_failures_leave_the_previous_snapshot_intact() {
        let mut link = Sim {
            flags: 0x7f,
            ..Sim::default()
        };
        let (_, mv, _, _, info) = pollster::block_on(status(&mut link, 0xd6)).unwrap();
        assert_eq!((mv, info.adc), (5010, 2505));
        assert!(info.extra && info.limited && info.recovering && info.debug);
        assert!(info.pending && info.read_only && info.save_failed);
        let original = link.config.clone();
        let mut edited = original.clone();
        edited.fps = 35;
        let expected = Some(digest(&original.encode().unwrap()));
        assert!(
            pollster::block_on(transfer(&mut link, Some(edited.clone()), expected))
                .unwrap_err()
                .contains("read-only")
        );
        assert_eq!(link.writes, 0);
        link.flags = 0;
        link.refuse_save = true;
        assert!(
            pollster::block_on(transfer(&mut link, Some(edited), expected))
                .unwrap_err()
                .contains("Storage unavailable")
        );
        assert_eq!(link.writes, 1);
        assert_eq!(link.config, original);
        let (actual, ..) = pollster::block_on(transfer(&mut link, None, None)).unwrap();
        assert_eq!(actual, original);
    }

    #[test]
    fn read_apply_verify() {
        let mut link = Sim::default();
        let (mut c, locks, mv) = pollster::block_on(transfer(&mut link, None, None)).unwrap();
        let expected = digest(&c.encode().unwrap());
        assert_eq!((locks, mv, link.writes), (4, 5010, 0));
        c.light.zone = 3;
        c.map.keys[2][4] = isycat::binding(4);
        let (read, ..) =
            pollster::block_on(transfer(&mut link, Some(c.clone()), Some(expected))).unwrap();
        assert_eq!(c, read);
        assert!(
            pollster::block_on(transfer(&mut link, Some(Config::default()), Some(expected)))
                .unwrap_err()
                .contains("changed")
        );
        assert_eq!(link.config, c);
        assert_eq!(link.writes, 1);
    }
}

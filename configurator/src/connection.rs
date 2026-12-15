use isycat::{
    Config, SIZE, VERSION,
    protocol::{CHUNK, SIGNATURE, digest},
};
type Packet = [u8; 32];
type Result<T> = std::result::Result<T, String>;
type Snapshot = (Config, u8, u16);
trait Transport {
    async fn exchange(&mut self, packet: Packet) -> Result<Packet>;
}
async fn transfer(link: &mut impl Transport, apply: Option<Config>) -> Result<Snapshot> {
    let mut request = [0; 32];
    request[0] = 0xd0;
    let hello = link.exchange(request).await?;
    if hello[0] != 0xd0
        || &hello[1..13] != SIGNATURE
        || hello[13] != VERSION
        || hello[18..20] != (SIZE as u16).to_le_bytes()
    {
        return Err(
            "This keyboard does not speak the expected dittoKEYS protocol. No changes were sent."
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
            let response = link.exchange(p).await?;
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
    c.game.active = hello[17] != 0;
    Ok((c, hello[14], u16::from_le_bytes([hello[15], hello[16]])))
}
pub fn start(apply: Option<Config>, complete: impl FnOnce(Result<Snapshot>) + Send + 'static) {
    #[cfg(not(target_family = "wasm"))]
    std::thread::spawn(move || {
        complete(
            desktop::open().and_then(|mut link| pollster::block_on(transfer(&mut link, apply))),
        )
    });
    #[cfg(target_family = "wasm")]
    wasm_bindgen_futures::spawn_local(async move {
        let mut link = match web::open().await {
            Ok(l) => l,
            Err(e) => return complete(Err(e)),
        };
        let result = transfer(&mut link, apply).await;
        link.close().await;
        complete(result);
    });
}
#[cfg(not(target_family = "wasm"))]
mod desktop {
    use super::*;
    use hidapi::{HidApi, HidDevice};
    pub fn open() -> Result<HidDevice> {
        let api = HidApi::new().map_err(|e| e.to_string())?;
        let mut matches = api.device_list().filter(|d| {
            d.vendor_id() == 0x04d8
                && d.product_id() == 0xeed2
                && d.usage_page() == 0xff60
                && d.usage() == 0x61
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
    }
    impl Transport for Sim {
        async fn exchange(&mut self, mut p: Packet) -> Result<Packet> {
            self.session.request(
                &mut self.config,
                &mut p,
                Status {
                    locks: 4,
                    millivolts: 5010,
                    game: false,
                },
                |_| {
                    self.writes += 1;
                    true
                },
            );
            Ok(p)
        }
    }
    #[test]
    fn read_apply_verify() {
        let mut link = Sim::default();
        let (mut c, locks, mv) = pollster::block_on(transfer(&mut link, None)).unwrap();
        assert_eq!((locks, mv, link.writes), (4, 5010, 0));
        c.light.zone = 3;
        c.map.keys[2][4] = isycat::binding(4);
        let (read, ..) = pollster::block_on(transfer(&mut link, Some(c.clone()))).unwrap();
        assert_eq!(c, read);
        assert_eq!(link.writes, 1);
    }
}

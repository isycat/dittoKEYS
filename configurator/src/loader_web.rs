//! A single user-selected Web Serial session for checking or updating a CTRL.
use super::Result;
#[cfg(not(feature = "loader-test"))]
use super::reason;
#[cfg(feature = "loader-test")]
use firmware_image::update::Error;
#[cfg(not(feature = "loader-test"))]
use firmware_image::{
    Image,
    samba::{Preview, Probe},
};
use js_sys::{Array, Date, Function, Object, Promise, Reflect, Uint8Array};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};

const IDS: [(&str, u16); 2] = [("usbVendorId", 0x03eb), ("usbProductId", 0x6124)];

fn error(e: JsValue) -> String {
    format!("Web Serial error: {e:?}")
}
fn get(target: &JsValue, key: &str) -> Result<JsValue> {
    Reflect::get(target, &key.into()).map_err(error)
}
fn call(target: &JsValue, key: &str, args: &Array) -> Result<JsValue> {
    get(target, key)?
        .dyn_into::<Function>()
        .map_err(error)?
        .apply(target, args)
        .map_err(error)
}
fn options(fields: &[(&str, JsValue)]) -> Result<Object> {
    let obj = Object::new();
    for (name, value) in fields {
        if !Reflect::set(&obj, &(*name).into(), value).map_err(error)? {
            return Err(format!("Cannot set Web Serial option {name}."));
        }
    }
    Ok(obj)
}
// A closed port handle belongs to exactly one review. Never search the
// browser's list of previously authorized devices for a substitute.
#[derive(Clone)]
pub(super) struct Selection(JsValue);

async fn select() -> Result<Selection> {
    let serial = get(&get(&js_sys::global(), "navigator")?, "serial")?;
    if serial.is_undefined() || serial.is_null() {
        return Err("Web Serial requires a supported browser on HTTPS or localhost.".into());
    }
    let filter = options(&IDS.map(|(key, value)| (key, value.into())))?;
    let opts = options(&[("filters", Array::of1(&filter).into())])?;
    // Keep requestPort within the click's transient user activation.
    let request = call(&serial, "requestPort", &Array::of1(&opts))?;
    let port = JsFuture::from(Promise::resolve(&request))
        .await
        .map_err(error)?;
    Ok(Selection(port))
}

fn validate(port: &JsValue) -> Result<()> {
    let info = call(port, "getInfo", &Array::new())?;
    for (key, value) in IDS {
        if get(&info, key)?.as_f64() != Some(value.into()) {
            return Err("The selected port is not a SAM-BA loader.".into());
        }
    }
    Ok(())
}

// Serial operations resolve with undefined or a read result object. Only
// the timer resolves to null. Clear it also when the operation rejects.
async fn timed(operation: &JsValue, ms: i32) -> Result<Option<JsValue>> {
    let global = js_sys::global();
    let mut timer = None;
    let timeout = Promise::new(&mut |resolve, reject| match call(
        &global,
        "setTimeout",
        &Array::of3(&resolve, &ms.into(), &JsValue::NULL),
    ) {
        Ok(id) => timer = Some(id),
        Err(e) => {
            let _ = reject.call1(&JsValue::UNDEFINED, &e.into());
        }
    });
    let settled = JsFuture::from(Promise::race(&Array::of2(operation, &timeout))).await;
    if let Some(id) = timer {
        let _ = call(&global, "clearTimeout", &Array::of1(&id));
    }
    let value = settled.map_err(error)?;
    Ok((!value.is_null()).then_some(value))
}

async fn finish(target: &JsValue, action: &str) -> Result<()> {
    let operation = call(target, action, &Array::new())?;
    timed(&operation, 1000)
        .await?
        .ok_or_else(|| format!("Web Serial {action} timed out."))?;
    Ok(())
}

pub(super) struct Port {
    reader: JsValue,
    writer: JsValue,
    pending: Option<JsValue>,
}

impl Port {
    #[cfg(feature = "loader-test")]
    async fn send_bytes(&mut self, data: &[u8]) -> Result<()> {
        // writer.write() can resolve when bytes have only reached the browser
        // pipe. Give the monitor separate turns for the S header, its binary
        // payload and the following command, as mdloader does on buffered I/O.
        self.pause_ms(1).await?;
        let bytes = Uint8Array::from(data);
        let operation = call(&self.writer, "write", &Array::of1(&bytes))?;
        timed(&operation, 1000)
            .await?
            .ok_or("Firmware transfer timed out.")?;
        self.pause_ms(1).await
    }

    #[cfg(feature = "loader-test")]
    async fn pause_ms(&mut self, ms: u32) -> Result<()> {
        let timer = Promise::new(&mut |resolve, reject| {
            if let Err(e) = call(
                &js_sys::global(),
                "setTimeout",
                &Array::of2(&resolve, &ms.into()),
            ) {
                let _ = reject.call1(&JsValue::UNDEFINED, &e.into());
            }
        });
        JsFuture::from(timer).await.map_err(error)?;
        Ok(())
    }

    async fn transfer(
        &mut self,
        command: &str,
        buf: &mut [u8],
        version: bool,
        deadline: f64,
    ) -> Result<usize> {
        let remaining = || {
            let ms = (deadline - Date::now()).min(1000.) as i32;
            if ms <= 0 {
                Err("Bootloader exchange timed out.".to_owned())
            } else {
                Ok(ms)
            }
        };
        let ms = remaining()?;
        let bytes = Uint8Array::from(command.as_bytes());
        let write = call(&self.writer, "write", &Array::of1(&bytes))?;
        timed(&write, ms)
            .await?
            .ok_or("Bootloader request timed out.")?;
        let limit = buf.len();
        let mut used = 0;
        while used < limit {
            let ms = remaining()?;
            let read = match self.pending.take() {
                Some(read) => read,
                None => call(&self.reader, "read", &Array::new())?,
            };
            let Some(reply) = timed(&read, ms).await? else {
                // Some loaders omit the version line terminator. The read
                // remains outstanding, so reuse it for the next command.
                if version && used > 0 {
                    self.pending = Some(read);
                    break;
                }
                return Err("Bootloader reply timed out.".into());
            };
            if get(&reply, "done")?.as_bool() != Some(false) {
                return Err("Bootloader disconnected.".into());
            }
            let chunk = get(&reply, "value")?
                .dyn_into::<Uint8Array>()
                .map_err(error)?;
            let n = chunk.length() as usize;
            if n == 0 || n > limit - used {
                return Err("Unexpected bootloader reply length.".into());
            }
            chunk.copy_to(&mut buf[used..used + n]);
            used += n;
            if version && (buf[..used].ends_with(b"\n\r") || buf[..used].ends_with(b"\r\n")) {
                break;
            }
        }
        Ok(used)
    }
}

#[cfg(feature = "loader-test")]
impl firmware_image::update::device::Link for Port {
    fn now_ms(&self) -> u64 {
        // performance.now is monotonic, including when wall time changes.
        get(&js_sys::global(), "performance")
            .and_then(|p| call(&p, "now", &Array::new()))
            .ok()
            .and_then(|time| time.as_f64())
            .unwrap_or_else(Date::now) as u64
    }

    async fn exchange(
        &mut self,
        command: &str,
        reply: &mut [u8],
    ) -> std::result::Result<(), firmware_image::update::Error> {
        // A zero-length buffer deliberately skips reading. The deadline is
        // per command so a stream of tiny fragments cannot extend it forever.
        self.transfer(command, reply, false, Date::now() + 2000.)
            .await
            .map(|_| ())
            .map_err(|_| firmware_image::update::Error::Transport)
    }

    async fn version(&mut self) -> std::result::Result<Vec<u8>, firmware_image::update::Error> {
        let mut bytes = vec![0; 127];
        let n = self
            .transfer("V#", &mut bytes, true, Date::now() + 3000.)
            .await
            .map_err(|_| firmware_image::update::Error::Transport)?;
        bytes.truncate(n);
        Ok(bytes)
    }
}

#[cfg(feature = "loader-test")]
impl super::ram::Wire for Port {
    async fn send(&mut self, data: &[u8]) -> std::result::Result<(), Error> {
        self.send_bytes(data).await.map_err(|_| Error::Transport)
    }
    async fn pause(&mut self, ms: u32) -> std::result::Result<(), Error> {
        self.pause_ms(ms).await.map_err(|_| Error::Transport)
    }
}

#[cfg(not(feature = "loader-test"))]
async fn compare(mut probe: Probe<'_>, link: &mut Port) -> Result<Preview> {
    let deadline = Date::now() + 60_000.;
    let mut buf = [0u8; 500];
    while let Some(command) = probe.request() {
        let expected = probe.reply_len();
        let limit = expected.unwrap_or(127);
        let used = link
            .transfer(&command, &mut buf[..limit], expected.is_none(), deadline)
            .await?;
        probe.receive(&buf[..used], true).map_err(reason)?;
    }
    probe
        .preview()
        .ok_or_else(|| "Bootloader check incomplete.".into())
}

async fn session<T>(port: &JsValue, action: impl AsyncFnOnce(&mut Port) -> Result<T>) -> Result<T> {
    let reader = call(&get(port, "readable")?, "getReader", &Array::new())?;
    let result: Result<T> = async {
        let writer = call(&get(port, "writable")?, "getWriter", &Array::new())?;
        let mut link = Port {
            reader: reader.clone(),
            writer,
            pending: None,
        };
        let checked = action(&mut link).await;
        if checked.is_err() {
            let _ = finish(&link.writer, "abort").await;
        }
        let release = call(&link.writer, "releaseLock", &Array::new());
        let value = checked?;
        release?;
        Ok(value)
    }
    .await;
    let cancel = finish(&reader, "cancel").await;
    let release = call(&reader, "releaseLock", &Array::new());
    let value = result?;
    cancel?;
    release?;
    Ok(value)
}

async fn with_port<T>(
    selected: &Selection,
    action: impl AsyncFnOnce(&mut Port) -> Result<T>,
) -> Result<T> {
    let port = selected.0.clone();
    validate(&port)?;
    let opts = options(&[
        ("baudRate", 115200.into()),
        // The default 255-byte pipe can wrap in the first helper payload.
        // Accommodate a complete CTRL session even with a full firmware image.
        ("bufferSize", (1024 * 1024).into()),
        ("dataBits", 8.into()),
        ("stopBits", 1.into()),
        ("parity", "none".into()),
        ("flowControl", "none".into()),
    ])?;
    let opening = call(&port, "open", &Array::of1(&opts))?;
    if timed(&opening, 5000).await?.is_none() {
        // Web Serial has no abort signal for open(). Close a late success.
        spawn_local(async move {
            if JsFuture::from(Promise::resolve(&opening)).await.is_ok() {
                let _ = finish(&port, "close").await;
            }
        });
        return Err("Opening the bootloader port timed out.".into());
    }
    let result = session(&port, action).await;
    let closed = finish(&port, "close").await;
    let value = result?;
    closed?;
    Ok(value)
}

#[cfg(not(feature = "loader-test"))]
pub(super) async fn check(image: &Image, backup: &[u8]) -> Result<Preview> {
    let probe = Probe::new(image, backup).map_err(reason)?;
    with_port(&select().await?, async move |link| {
        compare(probe, link).await
    })
    .await
}

#[cfg(feature = "loader-test")]
pub(super) async fn update(job: super::Job, reviewed: Option<Selection>) -> Result<String> {
    let selected = match reviewed {
        Some(previous) => previous,
        None => select().await?,
    };
    with_port(&selected, async |link| {
        super::execute(link, job, selected.clone()).await
    })
    .await
}

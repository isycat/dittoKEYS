use super::*;
use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use std::{future::poll_fn, pin::pin, task::Poll};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
fn get(obj: &JsValue, k: &str) -> Result<JsValue> {
    Reflect::get(obj, &k.into()).map_err(error)
}
fn error(e: JsValue) -> String {
    let name = Reflect::get(&e, &"name".into())
        .ok()
        .and_then(|v| v.as_string());
    match name.as_deref() {
        Some("SecurityError" | "NotAllowedError") => "WebHID access is blocked. Allow HID devices for this site, then click Connect keyboard.".into(),
        Some("AbortError" | "NotFoundError") => "No keyboard selected. Click Connect keyboard to try again.".into(),
        Some("NetworkError" | "InvalidStateError" | "NotReadableError") => "Unable to reach the keyboard. Check the USB connection, close other configurators and reconnect.".into(),
        _ => "The browser could not complete the WebHID request. Reconnect the keyboard and try again.".into(),
    }
}
fn call(obj: &JsValue, key: &str, args: &Array) -> Result<JsValue> {
    get(obj, key)?
        .dyn_into::<Function>()
        .map_err(error)?
        .apply(obj, args)
        .map_err(error)
}
async fn wait(value: JsValue) -> Result<JsValue> {
    JsFuture::from(Promise::resolve(&value))
        .await
        .map_err(error)
}
pub struct Link {
    device: JsValue,
}
pub fn request() -> Result<JsValue> {
    let global = js_sys::global();
    if get(&global, "isSecureContext")?.as_bool() == Some(false) {
        return Err(
            "WebHID requires HTTPS or localhost. Open the configurator on a secure connection."
                .into(),
        );
    }
    let navigator = get(&global, "navigator")?;
    let hid = get(&navigator, "hid")?;
    if hid.is_null() || hid.is_undefined() {
        return Err(
            "This browser does not support WebHID. Use desktop Chrome, Edge or the dittoKEYS app."
                .into(),
        );
    }
    if let Ok(activation) = get(&navigator, "userActivation")
        && let Ok(active) = get(&activation, "isActive")
        && active.as_bool() == Some(false)
    {
        return Err("Click Connect keyboard to open the browser's device chooser.".into());
    }
    let filter = Object::new();
    for (name, value) in [
        ("vendorId", isycat::board::VID),
        ("productId", isycat::board::PID),
        ("usagePage", RAW_USAGE_PAGE),
        ("usage", RAW_USAGE),
    ] {
        Reflect::set(&filter, &name.into(), &JsValue::from(value)).map_err(error)?;
    }
    let opts = Object::new();
    Reflect::set(&opts, &"filters".into(), &Array::of1(&filter)).map_err(error)?;
    call(&hid, "requestDevice", &Array::of1(&opts))
}

fn matches(device: &JsValue) -> bool {
    let number = |obj: &JsValue, key: &str, expected: u16| {
        get(obj, key).ok().and_then(|v| v.as_f64()) == Some(f64::from(expected))
    };
    if !number(device, "vendorId", isycat::board::VID)
        || !number(device, "productId", isycat::board::PID)
    {
        return false;
    }
    let Ok(collections) =
        get(device, "collections").and_then(|v| v.dyn_into::<Array>().map_err(error))
    else {
        return false;
    };
    collections
        .iter()
        .any(|c| number(&c, "usagePage", RAW_USAGE_PAGE) && number(&c, "usage", RAW_USAGE))
}

pub async fn open(selection: JsValue) -> Result<Link> {
    let devices = wait(selection).await?.dyn_into::<Array>().map_err(error)?;
    if devices.length() == 0 {
        return Err("No keyboard selected. Click Connect keyboard to try again.".into());
    }
    // A single selection may return several interfaces of the composite
    // device. Only open the raw vendor collection, never the keyboard itself.
    let mut candidates = devices.iter().filter(matches);
    let device = candidates
        .next()
        .ok_or("The selected keyboard has no Drop CTRL configuration interface.")?;
    if candidates.next().is_some() {
        return Err(
            "More than one configuration interface matched. Connect one Drop CTRL at a time."
                .into(),
        );
    }
    if get(&device, "opened")?.as_bool() != Some(true) {
        wait(call(&device, "open", &Array::new())?).await?;
    }
    Ok(Link { device })
}
impl Link {
    pub async fn close(self) {
        if let Ok(p) = call(&self.device, "close", &Array::new()) {
            let _ = wait(p).await;
        }
    }
}
pub async fn delay() {
    let timer = Promise::new(&mut |resolve, reject| {
        if call(
            &js_sys::global(),
            "setTimeout",
            &Array::of2(&resolve, &250.into()),
        )
        .is_err()
        {
            let _ = reject.call0(&JsValue::UNDEFINED);
        }
    });
    let _ = JsFuture::from(timer).await;
}
impl Transport for &mut Link {
    async fn exchange(&mut self, packet: Packet) -> Result<Packet> {
        let (tx, rx) = futures_channel::oneshot::channel::<Packet>();
        let mut reply = Some(tx);
        let listener = Closure::<dyn FnMut(JsValue)>::new(move |e: JsValue| {
            if get(&e, "reportId").ok().and_then(|v| v.as_f64()) != Some(0.) {
                return;
            }
            let Ok(view) = get(&e, "data") else { return };
            let Ok(buf) = get(&view, "buffer") else {
                return;
            };
            let Ok(n) = get(&view, "byteLength") else {
                return;
            };
            if n.as_f64() != Some(32.) {
                return;
            }
            let start = get(&view, "byteOffset")
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or_default() as u32;
            let mut bytes = [0; 32];
            Uint8Array::new(&buf)
                .subarray(start, start + 32)
                .copy_to(&mut bytes);
            if let Some(tx) = reply.take() {
                let _ = tx.send(bytes);
            }
        });
        let (alarm, expired) = futures_channel::oneshot::channel();
        let mut alarm = Some(alarm);
        let expire = Closure::<dyn FnMut()>::new(move || {
            if let Some(tx) = alarm.take() {
                let _ = tx.send(());
            }
        });
        let global = js_sys::global();
        let timer = call(
            &global,
            "setTimeout",
            &Array::of2(expire.as_ref(), &1500.into()),
        )?;
        let args = Array::of2(&"inputreport".into(), listener.as_ref());
        let mut exchange = pin!(async {
            call(&self.device, "addEventListener", &args)?;
            wait(call(
                &self.device,
                "sendReport",
                &Array::of2(&0.into(), &Uint8Array::from(&packet[..])),
            )?)
            .await?;
            rx.await
                .map_err(|_| "Keyboard disconnected. Connect again.".to_string())
        });
        // An unplug may leave sendReport pending even before the input
        // report is due. Bound the entire transaction and always clean up.
        let mut expired = pin!(expired);
        let result = poll_fn(|cx| {
            if expired.as_mut().poll(cx).is_ready() {
                Poll::Ready(Err(
                    "Keyboard timed out. Check the USB connection and reconnect.".into(),
                ))
            } else {
                exchange.as_mut().poll(cx)
            }
        })
        .await;
        let _ = call(&self.device, "removeEventListener", &args);
        let _ = call(&global, "clearTimeout", &Array::of1(&timer));
        result
    }
}

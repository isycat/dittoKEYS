use super::*;
use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
fn get(obj: &JsValue, k: &str) -> Result<JsValue> {
    Reflect::get(obj, &k.into()).map_err(error)
}
fn error(e: JsValue) -> String {
    format!("WebHID error {e:?}")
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
pub async fn open() -> Result<Link> {
    let hid = get(&get(&js_sys::global(), "navigator")?, "hid")?;
    if hid.is_undefined() {
        return Err("Use a WebHID browser on HTTPS or localhost.".into());
    }
    let filter = Object::new();
    for (name, value) in [
        ("vendorId", isycat::board::VID),
        ("productId", isycat::board::PID),
        ("usagePage", 0xff60),
        ("usage", 0x61),
    ] {
        Reflect::set(&filter, &name.into(), &JsValue::from(value)).map_err(error)?;
    }
    let opts = Object::new();
    Reflect::set(&opts, &"filters".into(), &Array::of1(&filter)).map_err(error)?;
    let devices = Array::from(&wait(call(&hid, "requestDevice", &Array::of1(&opts))?).await?);
    if devices.length() != 1 {
        return Err("Select one Drop CTRL configuration interface.".into());
    }
    let device = devices.get(0);
    wait(call(&device, "open", &Array::new())?).await?;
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
        use std::{cell::RefCell, rc::Rc};
        let (tx, rx) = futures_channel::oneshot::channel::<Result<Packet>>();
        let tx = Rc::new(RefCell::new(Some(tx)));
        let timeout = tx.clone();
        let listener = Closure::<dyn FnMut(JsValue)>::new(move |e: JsValue| {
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
            if let Some(tx) = tx.borrow_mut().take() {
                let _ = tx.send(Ok(bytes));
            }
        });
        let expire = Closure::<dyn FnMut()>::new(move || {
            if let Some(tx) = timeout.borrow_mut().take() {
                let _ = tx.send(Err("Keyboard timed out.".into()));
            }
        });
        let global = js_sys::global();
        let timer = call(
            &global,
            "setTimeout",
            &Array::of2(expire.as_ref(), &1500.into()),
        )?;
        let args = Array::of2(&"inputreport".into(), listener.as_ref());
        call(&self.device, "addEventListener", &args)?;
        let result = async {
            wait(call(
                &self.device,
                "sendReport",
                &Array::of2(&0.into(), &Uint8Array::from(&packet[..])),
            )?)
            .await?;
            rx.await.map_err(|_| "Disconnected".to_string())?
        }
        .await;
        let _ = call(&self.device, "removeEventListener", &args);
        let _ = call(&global, "clearTimeout", &Array::of1(&timer));
        result
    }
}

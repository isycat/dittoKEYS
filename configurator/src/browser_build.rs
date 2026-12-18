//! Load the provider-hosted runtime only for an explicitly requested build.
use super::Result;
use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use std::cell::RefCell;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
fn err(e: JsValue) -> String {
    format!("CheerpX build failed. {e:?}")
}
fn get(v: &JsValue, k: &str) -> Result<JsValue> {
    Reflect::get(v, &k.into()).map_err(err)
}
fn object(fields: &[(&str, JsValue)]) -> Result<JsValue> {
    let obj = Object::new();
    for (name, value) in fields {
        Reflect::set(&obj, &(*name).into(), value).map_err(err)?;
    }
    Ok(obj.into())
}
async fn call(v: &JsValue, k: &str, args: &[JsValue]) -> Result<JsValue> {
    let f = get(v, k)?.dyn_into::<Function>().map_err(err)?;
    let args = args.iter().cloned().collect::<Array>();
    let result = f.apply(v, &args).map_err(err)?;
    JsFuture::from(Promise::resolve(&result)).await.map_err(err)
}
pub fn available() -> bool {
    option_env!("DITTOKEYS_WEB_IMAGE").is_some()
        && get(&js_sys::global(), "crossOriginIsolated")
            .ok()
            .and_then(|v| v.as_bool())
            == Some(true)
}
struct Guest {
    linux: JsValue,
    input: JsValue,
    output: JsValue,
    _lock: DiskLock,
}

// Both the writable root overlay and the output device persist across tabs.
// Keep exclusive ownership for the whole mount, including warm idle time.
struct DiskLock(Function);

impl Drop for DiskLock {
    fn drop(&mut self) {
        let _ = self.0.call0(&JsValue::UNDEFINED);
    }
}

async fn lock_disk(image: &str) -> Result<DiskLock> {
    let locks = get(&get(&js_sys::global(), "navigator")?, "locks")?;
    if locks.is_null() || locks.is_undefined() {
        return Err("This browser cannot reserve the build disk.".into());
    }
    let request = get(&locks, "request")?
        .dyn_into::<Function>()
        .map_err(err)?;
    let options = object(&[("ifAvailable", true.into())])?;
    let mut release = None;
    let held = Promise::new(&mut |resolve, _| release = Some(DiskLock(resolve)));
    let mut notify = None;
    let granted = Promise::new(&mut |resolve, _| notify = Some(resolve));
    let notify = notify.unwrap();
    let callback = Closure::<dyn FnMut(JsValue) -> Promise>::new(move |lock: JsValue| {
        let ok = !lock.is_null() && !lock.is_undefined();
        let _ = notify.call1(&JsValue::UNDEFINED, &ok.into());
        held.clone()
    });
    let pending = request
        .call3(
            &locks,
            &format!("dittokeys-{image}").into(),
            &options,
            callback.as_ref(),
        )
        .map_err(err)?;
    // A rejected request never invokes the callback. Race both so the UI
    // receives that error without waiting on the grant notification.
    let ok = JsFuture::from(Promise::race(&Array::of2(&granted, &pending)))
        .await
        .map_err(err)?;
    if ok.as_bool() != Some(true) {
        return Err("The build disk is in use. Close the other build tab and retry.".into());
    }
    Ok(release.unwrap())
}

fn request_id() -> Result<[u8; 16]> {
    let crypto = get(&js_sys::global(), "crypto")?;
    let random = get(&crypto, "getRandomValues")?
        .dyn_into::<Function>()
        .map_err(err)?;
    let data = Uint8Array::new_with_length(16);
    random.call1(&crypto, &data).map_err(err)?;
    let mut id = [0; 16];
    data.copy_to(&mut id);
    Ok(id)
}
thread_local! {static SESSION:RefCell<Option<Guest>>=const{RefCell::new(None)};}
async fn launch() -> Result<Guest> {
    let image = option_env!("DITTOKEYS_WEB_IMAGE").ok_or("Missing browser build image.")?;
    if !available() {
        return Err("Browser builds require a cross-origin isolated page.".into());
    }
    if image.is_empty()
        || !image
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err("Invalid build image identifier.".into());
    }
    let lock = lock_disk(image).await?;
    let runtime = call(&js_sys::global(), "loadCheerpX", &[]).await?;
    let disk = call(
        &get(&runtime, "HttpBytesDevice")?,
        "create",
        &[format!("./{image}.ext2").into()],
    )
    .await?;
    let upper = call(
        &get(&runtime, "IDBDevice")?,
        "create",
        &[format!("ditto-{image}").into()],
    )
    .await?;
    let root = call(&get(&runtime, "OverlayDevice")?, "create", &[disk, upper]).await?;
    let input = call(&get(&runtime, "DataDevice")?, "create", &[]).await?;
    let output = call(
        &get(&runtime, "IDBDevice")?,
        "create",
        &[format!("ditto-out-{image}").into()],
    )
    .await?;
    let mounts = Array::new();
    for (kind, path, dev) in [
        ("ext2", "/", root),
        ("dir", "/input", input.clone()),
        ("dir", "/output", output.clone()),
    ] {
        mounts.push(&object(&[
            ("type", kind.into()),
            ("path", path.into()),
            ("dev", dev),
        ])?);
    }
    for (kind, path) in [("devs", "/dev"), ("proc", "/proc")] {
        mounts.push(&object(&[("type", kind.into()), ("path", path.into())])?);
    }
    let options = object(&[("mounts", mounts.into())])?;
    let linux = call(&get(&runtime, "Linux")?, "create", &[options]).await?;
    Ok(Guest {
        linux,
        input,
        output,
        _lock: lock,
    })
}
pub async fn build(request: Vec<u8>) -> Result<(Vec<u8>, String)> {
    let start = js_sys::Date::now();
    let id = request_id()?;
    let request = build_guest::browser_request(id, &request)?;
    let guest = match SESSION.with(|s| s.take()) {
        Some(v) => v,
        None => launch().await?,
    };
    call(
        &guest.input,
        "writeFile",
        &["/request".into(), Uint8Array::from(&request[..]).into()],
    )
    .await?;
    let options = object(&[
        ("uid", 1000.into()),
        ("gid", 1000.into()),
        ("cwd", "/work".into()),
    ])?;
    let outcome = call(
        &guest.linux,
        "run",
        &[
            "/usr/bin/ditto-build".into(),
            Array::of1(&"--browser".into()).into(),
            options,
        ],
    )
    .await?;
    if get(&outcome, "status")?.as_f64() != Some(0.) {
        return Err("The build guest stopped before returning a result.".into());
    }
    let blob = call(&guest.output, "readFileAsBlob", &["/response".into()]).await?;
    if blob.is_null() || blob.is_undefined() {
        return Err("The compiler produced no output.".into());
    }
    let size = get(&blob, "size")?.as_f64().unwrap_or_default();
    if !(21.0..=build_guest::BROWSER_REPLY_LIMIT as f64).contains(&size) {
        return Err("Invalid guest output.".into());
    }
    let data = Uint8Array::new(&call(&blob, "arrayBuffer", &[]).await?);
    if size != f64::from(data.length()) {
        return Err("Incomplete guest output.".into());
    }
    let reply = data.to_vec();
    let payload = build_guest::browser_payload(id, &reply)?;
    SESSION.with(|s| s.replace(Some(guest)));
    let image = build_guest::verify(payload)?;
    Ok((
        image,
        format!("CheerpX · {:.2} s", (js_sys::Date::now() - start) / 1000.),
    ))
}

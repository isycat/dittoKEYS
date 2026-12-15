//! Load the provider-hosted runtime only for an explicitly requested build.
use super::Result;
use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use std::cell::RefCell;
use wasm_bindgen::{JsCast, JsValue};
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
    })
}
pub async fn build(request: Vec<u8>) -> Result<(Vec<u8>, String)> {
    let start = js_sys::Date::now();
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
    if blob.is_null()
        || !get(&blob, "size")?
            .as_f64()
            .is_some_and(|n| n <= 256. * 1024.)
    {
        return Err("Invalid guest output.".into());
    }
    let reply = Uint8Array::new(&call(&blob, "arrayBuffer", &[]).await?).to_vec();
    SESSION.with(|s| s.replace(Some(guest)));
    let image = build_guest::verify(&reply)?;
    Ok((
        image,
        format!("CheerpX · {:.2} s", (js_sys::Date::now() - start) / 1000.),
    ))
}

//! Only the guest runs Cargo. The host checks both request and response.
pub const GAME: &str = include_str!("../../isycat/src/game_mode.rs");
type Result<T> = std::result::Result<T, String>;
#[cfg(target_family = "wasm")]
#[path = "browser_build.rs"]
mod browser;
#[cfg(not(target_family = "wasm"))]
fn directory() -> Option<std::path::PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("build-vm"))
}
pub fn available() -> bool {
    #[cfg(target_family = "wasm")]
    {
        browser::available()
    }
    #[cfg(not(target_family = "wasm"))]
    {
        directory().is_some_and(|p| p.join("root.raw").is_file() && p.join("kernel").is_file())
    }
}

#[cfg(not(target_family = "wasm"))]
static SESSION: std::sync::Mutex<Option<build_vm::Vm>> = std::sync::Mutex::new(None);
#[cfg(not(target_family = "wasm"))]
pub fn shutdown() {
    let vm = SESSION.lock().unwrap_or_else(|e| e.into_inner()).take();
    drop(vm);
}
#[cfg(not(target_family = "wasm"))]
fn build(request: Vec<u8>) -> Result<(Vec<u8>, String)> {
    use std::time::{Duration, Instant};
    let begin = Instant::now();
    let mut slot = SESSION.try_lock().map_err(|_| "Build VM is busy.")?;
    if slot.is_none() {
        let dir = directory().ok_or("Missing build tools directory.")?;
        *slot =
            Some(build_vm::Vm::launch(dir, Duration::from_secs(30)).map_err(|e| e.to_string())?);
    }
    let vm = slot.as_mut().unwrap();
    let backend = vm.backend().name();
    let result = vm.exchange(&request, Duration::from_secs(60));
    let bytes = match result {
        Ok(reply) => build_guest::verify(&reply)?,
        Err(error) => {
            *slot = None;
            return Err(error.to_string());
        }
    };
    Ok((
        bytes,
        format!(
            "{} · {:.2} s",
            backend.to_uppercase(),
            begin.elapsed().as_secs_f32()
        ),
    ))
}
pub fn start(
    source: String,
    via: bool,
    complete: impl FnOnce(Result<(Vec<u8>, String)>) + Send + 'static,
) {
    let request = match build_guest::request(&source, via) {
        Ok(request) => request,
        Err(error) => return complete(Err(error)),
    };
    #[cfg(target_family = "wasm")]
    wasm_bindgen_futures::spawn_local(async move { complete(browser::build(request).await) });
    #[cfg(not(target_family = "wasm"))]
    std::thread::spawn(move || complete(build(request)));
}

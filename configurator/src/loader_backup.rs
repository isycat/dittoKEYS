//! An append-only recovery history per SAMD51 serial number. The caller
//! checks the binding to the observed device and flash geometry with
//! firmware-image. Neither a USB product ID nor an application serial suffices.
use firmware_image::update::MAX_RECORD_BYTES;

type Result<T> = std::result::Result<T, String>;
const CONFLICT: &str =
    "A different recovery record already exists for this keyboard. The original was kept.";
const MISSING: &str = "No local recovery record was found for this keyboard.";
const INVALID: &str = "Recovery record is empty, oversized or unreadable.";
const CHANGED: &str =
    "The recovery history changed during the operation. Check the keyboard again.";
const FULL: &str = "Recovery storage is full for this keyboard. All existing records were kept.";
const SLOTS: usize = 64;

// Keep pre-rotation records addressable under their original names.
fn slot(key: &str, index: usize) -> String {
    if index == 0 {
        key.to_owned()
    } else {
        format!("{key}-{index:02}")
    }
}

// Check the whole bounded index, including one overflow sentinel. A gap
// must never be treated as an invitation to reuse an earlier slot.
fn latest(mut exists: impl FnMut(usize) -> Result<bool>) -> Result<Option<usize>> {
    let mut next = 0;
    for i in 0..=SLOTS {
        if exists(i)? {
            if i != next || i == SLOTS {
                return Err("Recovery history is incomplete or incompatible.".into());
            }
            next += 1;
        }
    }
    Ok(next.checked_sub(1))
}

fn destination(previous: Option<(usize, Vec<u8>)>, record: &[u8], rotate: bool) -> Result<usize> {
    match previous {
        None => Ok(0),
        Some((index, bytes)) if bytes == record => Ok(index),
        Some(_) if !rotate => Err(CONFLICT.into()),
        Some((index, _)) if index + 1 == SLOTS => Err(FULL.into()),
        Some((index, _)) => Ok(index + 1),
    }
}

fn key(device: [u8; 16]) -> Result<String> {
    if device == [0; 16] || device == [255; 16] {
        return Err("Missing unique device identifier.".into());
    }
    Ok(format!("{:032x}", u128::from_be_bytes(device)))
}

fn check(len: usize) -> Result<()> {
    if !(1..=MAX_RECORD_BYTES).contains(&len) {
        return Err(INVALID.into());
    }
    Ok(())
}

// The standalone browser harness exercises first-write conflicts separately.
#[cfg(target_family = "wasm")]
#[allow(dead_code)]
pub(super) async fn save(device: [u8; 16], record: &[u8]) -> Result<Vec<u8>> {
    write(device, record, false).await
}

/// Call only after explicit confirmation and a fresh verification that the
/// recovery image matches the currently installed application.
pub(super) async fn save_next(device: [u8; 16], record: &[u8]) -> Result<Vec<u8>> {
    write(device, record, true).await
}

async fn write(device: [u8; 16], record: &[u8], rotate: bool) -> Result<Vec<u8>> {
    check(record.len())?;
    let key = key(device)?;
    #[cfg(windows)]
    let bytes = local::append(&local::folder()?, &key, record, rotate)?;
    #[cfg(target_family = "wasm")]
    let bytes = browser::store(&key, record, rotate).await?;
    if bytes != record {
        return Err(CONFLICT.into());
    }
    Ok(bytes)
}

pub(super) async fn load(device: [u8; 16]) -> Result<Vec<u8>> {
    let key = key(device)?;
    #[cfg(windows)]
    let bytes = local::current(&local::folder()?, &key)?;
    #[cfg(target_family = "wasm")]
    let bytes = browser::read(&key).await?;
    bytes.map(|(_, data)| data).ok_or_else(|| MISSING.into())
}

#[cfg(windows)]
mod local {
    use super::*;
    use std::{
        fs::{self, OpenOptions},
        io::{self, Read, Write},
        os::windows::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, MOVEFILE_WRITE_THROUGH,
        MoveFileExW,
    };

    fn error(error: io::Error) -> String {
        format!("Recovery storage failed. {error}")
    }
    fn directory(path: &Path) -> Result<()> {
        let meta = fs::symlink_metadata(path).map_err(error)?;
        if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err("Expected a local recovery directory without links.".into());
        }
        Ok(())
    }

    pub(super) fn folder() -> Result<PathBuf> {
        let mut path = PathBuf::from(
            std::env::var_os("LOCALAPPDATA").ok_or("Local app data is unavailable.")?,
        );
        if !path.is_absolute() {
            return Err("Expected an absolute local app data path.".into());
        }
        directory(&path)?;
        for component in ["dittoKEYS", "recovery"] {
            path.push(component);
            match fs::create_dir(&path) {
                Ok(()) => (),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(error(e)),
            }
            directory(&path)?;
        }
        Ok(path)
    }

    pub(super) fn read(dir: &Path, key: &str) -> Result<Option<Vec<u8>>> {
        let path = dir.join(format!("{key}.bin"));
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(1)
            .open(path)
        {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(error(e)),
        };
        let meta = file.metadata().map_err(error)?;
        if !meta.is_file()
            || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || meta.len() > MAX_RECORD_BYTES as u64
        {
            return Err(INVALID.into());
        }
        let mut data = Vec::new();
        file.take(MAX_RECORD_BYTES as u64 + 1)
            .read_to_end(&mut data)
            .map_err(error)?;
        check(data.len())?;
        if data.len() as u64 != meta.len() {
            return Err(INVALID.into());
        }
        Ok(Some(data))
    }

    fn publish(tmp: &Path, to: &Path) -> io::Result<()> {
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let source = wide(tmp);
        let destination = wide(to);
        // SAFETY: Both NUL-terminated buffers live until the call returns.
        // No REPLACE_EXISTING or cross-volume copying, even under contention.
        if unsafe {
            MoveFileExW(
                source.as_ptr(),
                destination.as_ptr(),
                MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn store(dir: &Path, key: &str, record: &[u8]) -> Result<Vec<u8>> {
        check(record.len())?;
        if let Some(previous) = read(dir, key)? {
            if previous != record {
                return Err(CONFLICT.into());
            }
            return Ok(previous);
        }
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nonce = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".{key}-{}-{nonce}.tmp", std::process::id()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&tmp)
            .map_err(error)?;
        let result = file.write_all(record).and_then(|_| file.sync_all());
        drop(file);
        let result = result.and_then(|_| publish(&tmp, &dir.join(format!("{key}.bin"))));
        if let Err(e) = result {
            let _ = fs::remove_file(&tmp);
            if e.kind() != io::ErrorKind::AlreadyExists {
                return Err(error(e));
            }
        }
        let stored = read(dir, key)?.ok_or(MISSING)?;
        if stored != record {
            return Err(CONFLICT.into());
        }
        Ok(stored)
    }

    fn last(dir: &Path, key: &str) -> Result<Option<usize>> {
        latest(
            |i| match fs::symlink_metadata(dir.join(format!("{}.bin", slot(key, i)))) {
                Ok(meta)
                    if meta.is_file()
                        && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 =>
                {
                    Ok(true)
                }
                Ok(_) => Err(INVALID.into()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
                Err(e) => Err(error(e)),
            },
        )
    }
    pub(super) fn current(dir: &Path, key: &str) -> Result<Option<(usize, Vec<u8>)>> {
        let Some(index) = last(dir, key)? else {
            return Ok(None);
        };
        let bytes = read(dir, &slot(key, index))?.ok_or(CHANGED)?;
        if last(dir, key)? != Some(index) {
            return Err(CHANGED.into());
        }
        Ok(Some((index, bytes)))
    }
    pub(super) fn append(dir: &Path, key: &str, record: &[u8], rotate: bool) -> Result<Vec<u8>> {
        let index = destination(current(dir, key)?, record, rotate)?;
        let bytes = store(dir, &slot(key, index), record)?;
        if last(dir, key)? != Some(index) {
            return Err(CHANGED.into());
        }
        Ok(bytes)
    }
}

#[cfg(target_family = "wasm")]
mod browser {
    use super::*;
    use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};
    use wasm_bindgen_futures::JsFuture;

    const DB: &str = "dittoKEYS-recovery";
    const STORE: &str = "devices";
    fn error(e: JsValue) -> String {
        format!("Browser recovery storage failed. {e:?}")
    }
    fn get(target: &JsValue, name: &str) -> Result<JsValue> {
        Reflect::get(target, &name.into()).map_err(error)
    }
    fn set(target: &JsValue, name: &str, val: &JsValue) -> Result<()> {
        if !Reflect::set(target, &name.into(), val).map_err(error)? {
            return Err(format!("Cannot configure recovery storage ({name})."));
        }
        Ok(())
    }
    fn call(target: &JsValue, name: &str, args: &Array) -> Result<JsValue> {
        let f = get(target, name)?
            .dyn_into::<Function>()
            .map_err(|_| format!("Browser storage API {name} is unavailable."))?;
        f.apply(target, args).map_err(error)
    }

    async fn persist() -> Result<()> {
        let storage = get(&get(&js_sys::global(), "navigator")?, "storage")?;
        for method in ["persisted", "persist"] {
            let request = call(&storage, method, &Array::new())?;
            if JsFuture::from(Promise::resolve(&request))
                .await
                .map_err(error)?
                .as_bool()
                == Some(true)
            {
                return Ok(());
            }
        }
        Err(
            "The browser denied persistent storage. Keep your backup and use the desktop app."
                .into(),
        )
    }

    // Register all handlers before yielding to the event loop. IDB requests
    // may succeed before the surrounding transaction commits, so only the
    // transaction's complete event authorizes a fresh read.
    async fn wait(target: &JsValue, success: &str, errors: &[&str]) -> Result<()> {
        let event = Promise::new(&mut |resolve, reject| {
            let setup = || -> Result<()> {
                set(target, success, &resolve)?;
                for name in errors {
                    set(target, name, &reject)?;
                }
                Ok(())
            };
            if let Err(e) = setup() {
                let _ = reject.call1(&JsValue::UNDEFINED, &e.into());
            }
        });
        let result = JsFuture::from(event).await;
        for &name in errors.iter().chain([success].iter()) {
            let _ = set(target, name, &JsValue::NULL);
        }
        result.map(|_| ()).map_err(|event| {
            if get(&event, "type")
                .ok()
                .and_then(|v| v.as_string())
                .as_deref()
                == Some("blocked")
            {
                return "Close other dittoKEYS tabs and retry recovery storage.".into();
            }
            get(target, "error")
                .ok()
                .filter(|v| !v.is_null() && !v.is_undefined())
                .map(error)
                .unwrap_or_else(|| "Browser recovery transaction failed.".to_owned())
        })
    }

    struct Database(JsValue);
    impl Drop for Database {
        fn drop(&mut self) {
            let _ = call(&self.0, "close", &Array::new());
        }
    }
    impl Database {
        async fn open() -> Result<Self> {
            let factory = get(&js_sys::global(), "indexedDB")?;
            let request = call(&factory, "open", &Array::of2(&DB.into(), &1.into()))?;
            let upgrade = Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
                let Ok(target) = get(&event, "target") else {
                    return;
                };
                if get(&target, "result")
                    .and_then(|db| call(&db, "createObjectStore", &Array::of1(&STORE.into())))
                    .is_err()
                    && let Ok(tx) = get(&target, "transaction")
                {
                    let _ = call(&tx, "abort", &Array::new());
                }
            });
            set(&request, "onupgradeneeded", upgrade.as_ref())?;
            let opened = wait(&request, "onsuccess", &["onerror", "onblocked"]).await;
            set(&request, "onupgradeneeded", &JsValue::NULL)?;
            opened?;
            Ok(Self(get(&request, "result")?))
        }

        async fn request(&self, key: &str, data: Option<&[u8]>) -> Result<JsValue> {
            let args = Array::of1(&STORE.into());
            if data.is_some() {
                let opts = Object::new();
                set(&opts, "durability", &"strict".into())?;
                args.push(&"readwrite".into());
                args.push(&opts);
            }
            let tx = call(&self.0, "transaction", &args)?;
            if data.is_some() && get(&tx, "durability")?.as_string().as_deref() != Some("strict") {
                return Err(
                    "The browser does not support strict recovery storage durability.".into(),
                );
            }
            let store = call(&tx, "objectStore", &Array::of1(&STORE.into()))?;
            let request = if let Some(bytes) = data {
                // add is insert-only, even for simultaneous saves from two tabs.
                call(
                    &store,
                    "add",
                    &Array::of2(&Uint8Array::from(bytes), &key.into()),
                )?
            } else {
                call(&store, "get", &Array::of1(&key.into()))?
            };
            wait(&tx, "oncomplete", &["onabort"]).await?;
            get(&request, "result")
        }

        async fn read(&self, key: &str) -> Result<Option<Vec<u8>>> {
            let record = self.request(key, None).await?;
            if record.is_undefined() {
                return Ok(None);
            }
            let bytes = record
                .dyn_into::<Uint8Array>()
                .map_err(|_| INVALID.to_owned())?;
            check(bytes.length() as usize)?;
            Ok(Some(bytes.to_vec()))
        }

        // One read transaction gives a consistent index without copying up to
        // 64 full recovery images into the browser's JS and WASM heaps.
        async fn last(&self, key: &str) -> Result<Option<usize>> {
            let tx = call(&self.0, "transaction", &Array::of1(&STORE.into()))?;
            let store = call(&tx, "objectStore", &Array::of1(&STORE.into()))?;
            let mut requests = Vec::with_capacity(SLOTS + 1);
            for i in 0..=SLOTS {
                let name = slot(key, i);
                let request = call(&store, "getKey", &Array::of1(&name.as_str().into()))?;
                requests.push((name, request));
            }
            wait(&tx, "oncomplete", &["onabort"]).await?;
            latest(|i| {
                let (name, request) = &requests[i];
                let found = get(request, "result")?;
                if found.is_undefined() {
                    return Ok(false);
                }
                if found.as_string().as_ref() != Some(name) {
                    return Err(INVALID.into());
                }
                Ok(true)
            })
        }

        async fn current(&self, key: &str) -> Result<Option<(usize, Vec<u8>)>> {
            let Some(index) = self.last(key).await? else {
                return Ok(None);
            };
            let bytes = self.read(&slot(key, index)).await?.ok_or(CHANGED)?;
            if self.last(key).await? != Some(index) {
                return Err(CHANGED.into());
            }
            Ok(Some((index, bytes)))
        }
    }

    pub(super) async fn store(key: &str, record: &[u8], rotate: bool) -> Result<Vec<u8>> {
        persist().await?;
        let db = Database::open().await?;
        let previous = db.current(key).await?;
        if let Some((_, bytes)) = &previous
            && bytes == record
        {
            return Ok(bytes.clone());
        }
        let index = destination(previous, record, rotate)?;
        let name = slot(key, index);
        let result = db.request(&name, Some(record)).await;
        // Another tab may have claimed this exact slot. Never advance to the
        // next slot automatically. Only an identical readback is acceptable.
        let bytes = db
            .read(&name)
            .await?
            .ok_or_else(|| result.err().unwrap_or_else(|| MISSING.into()))?;
        if db.last(key).await? != Some(index) {
            return Err(CHANGED.into());
        }
        Ok(bytes)
    }
    pub(super) async fn read(key: &str) -> Result<Option<(usize, Vec<u8>)>> {
        Database::open().await?.current(key).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_per_device_keys_and_limits() {
        assert_eq!(key([0x12; 16]).unwrap(), "12121212121212121212121212121212");
        let mut id = [0; 16];
        id[15] = 1;
        assert_eq!(key(id).unwrap(), "00000000000000000000000000000001");
        assert!(key([0; 16]).is_err());
        assert!(key([255; 16]).is_err());
        assert!(check(0).is_err());
        assert!(check(MAX_RECORD_BYTES).is_ok());
        assert!(check(MAX_RECORD_BYTES + 1).is_err());
        assert_eq!(
            latest(|_| Ok(true)).unwrap_err(),
            "Recovery history is incomplete or incompatible."
        );
        assert!(destination(Some((SLOTS - 1, vec![1])), &[2], true).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn exclusive_persistence_readback_and_conflicts() {
        use std::{fs, thread};
        let root = std::env::temp_dir().join(format!(
            "dittoKEYS-recovery-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let k = key([9; 16]).unwrap();
        let other = key([8; 16]).unwrap();
        assert_eq!(local::read(&root, &k).unwrap(), None);
        // Two different updates cannot both win, even across a publish race.
        let outcomes = thread::scope(|s| {
            let a = s.spawn(|| local::store(&root, &k, &vec![1; MAX_RECORD_BYTES]));
            let b = s.spawn(|| local::store(&root, &k, &vec![2; MAX_RECORD_BYTES]));
            [a.join().unwrap(), b.join().unwrap()]
        });
        assert_eq!(outcomes.iter().filter(|out| out.is_ok()).count(), 1);
        let first = outcomes.into_iter().find_map(|r| r.ok()).unwrap();
        assert_eq!(local::store(&root, &k, &first).unwrap(), first);
        assert!(local::store(&root, &k, b"other").is_err());
        assert_eq!(local::read(&root, &k).unwrap().unwrap(), first);
        assert_eq!(
            local::current(&root, &k).unwrap().unwrap(),
            (0, first.clone())
        );
        assert!(local::append(&root, &k, b"new", false).is_err());
        assert_eq!(local::append(&root, &k, b"new", true).unwrap(), b"new");
        assert_eq!(local::append(&root, &k, b"new", true).unwrap(), b"new");
        assert_eq!(
            local::current(&root, &k).unwrap().unwrap(),
            (1, b"new".to_vec())
        );
        assert_eq!(local::read(&root, &k).unwrap().unwrap(), first);
        assert!(local::append(&root, &k, &first, false).is_err());
        assert_eq!(local::append(&root, &k, &first, true).unwrap(), first);
        assert_eq!(
            local::current(&root, &k).unwrap().unwrap(),
            (2, first.clone())
        );
        let last = root.join(format!("{k}-02.bin"));
        fs::write(&last, []).unwrap();
        assert!(local::current(&root, &k).is_err());
        assert!(local::append(&root, &k, b"third", true).is_err());
        fs::remove_file(root.join(format!("{k}-01.bin"))).unwrap();
        assert!(
            local::current(&root, &k)
                .unwrap_err()
                .contains("incomplete")
        );
        assert!(local::append(&root, &k, b"third", true).is_err());
        fs::remove_file(last).unwrap();
        assert_eq!(local::read(&root, &other).unwrap(), None);
        let damaged = root.join(format!("{other}.bin"));
        for size in [0, MAX_RECORD_BYTES + 1] {
            fs::write(&damaged, vec![0; size]).unwrap();
            assert!(local::read(&root, &other).is_err());
            assert!(local::store(&root, &other, b"other").is_err());
            assert_eq!(fs::metadata(&damaged).unwrap().len(), size as u64);
        }
        fs::remove_file(damaged).unwrap();
        fs::remove_file(root.join(format!("{k}.bin"))).unwrap();
        fs::remove_dir(root).unwrap();
    }
}

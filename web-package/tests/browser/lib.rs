//! Test-only WASM entry points. Compile the same WebHID and Web Serial files
//! as the app, without opening a window or connecting to any physical device.
use firmware_image::{
    Image,
    drop_ctrl_v1::{APPLICATION, check_binary},
};
use wasm_bindgen::prelude::*;

mod backup;
#[cfg(feature = "native")]
#[path = "../../../configurator/src/browser_build.rs"]
mod browser_build;

#[cfg(feature = "native")]
#[wasm_bindgen]
pub async fn browser_compile(source: &str, via: bool) -> Result<Vec<u8>> {
    let request = build_guest::request(source, via)?;
    let (binary, label) = browser_build::build(request).await?;
    assert!(label.starts_with("CheerpX"));
    Ok(binary)
}

// Exercise the real guest protocol, replacing only the compiler.
#[cfg(feature = "native")]
#[wasm_bindgen]
pub fn guest_reply(request: &[u8]) -> Result<Vec<u8>> {
    build_guest::browser_handle(request, |source, via| {
        if source == "broken" {
            return Err("error[E0425]: missing symbol".to_owned());
        }
        let mut bytes = image().bytes;
        bytes[8191] = via as u8;
        Ok(bytes)
    })
}
#[cfg(feature = "native")]
#[path = "../../../configurator/src/connection.rs"]
mod connection;
#[cfg(feature = "native")]
#[allow(dead_code)]
#[path = "../../../configurator/src/descriptor.rs"]
mod descriptor;
#[cfg(feature = "native")]
mod session;
#[cfg(feature = "native")]
use session::Ui;

// Separate WASM build so Cargo cannot unify the two protocol features.
#[cfg(all(feature = "via", not(feature = "native")))]
#[wasm_bindgen]
pub fn via_reply(bytes: &[u8]) -> Vec<u8> {
    let mut p: Packet = bytes.try_into().unwrap();
    let mut config = isycat::Config::default();
    assert!(!isycat::protocol::Session::default().request(
        &mut config,
        &mut p,
        Default::default(),
        |_| panic!("unexpected write")
    ));
    assert_eq!(config, isycat::Config::default());
    p.to_vec()
}

type Result<T> = std::result::Result<T, String>;
type Packet = [u8; 32];
const RAW_USAGE_PAGE: u16 = 0xff60;
const RAW_USAGE: u16 = 0x61;
trait Transport {
    async fn exchange(&mut self, packet: Packet) -> Result<Packet>;
}
#[cfg(not(feature = "loader-test"))]
fn reason(e: firmware_image::samba::Error) -> String {
    format!("{e:?}")
}
#[allow(dead_code)]
#[path = "../../../configurator/src/web_hid.rs"]
mod hid;
#[path = "../../../configurator/src/loader_web.rs"]
mod serial;

#[cfg(feature = "loader-test")]
#[path = "../../../configurator/src/loader_ram.rs"]
mod ram;
#[cfg(feature = "loader-test")]
mod update;

// Basic stream tests send only read commands. The full updater test runs
// separately against the in-memory SAM-BA transaction peer.
#[cfg(feature = "loader-test")]
#[derive(Default)]
struct Job(
    std::rc::Rc<std::cell::RefCell<Option<serial::Selection>>>,
    Option<update::Step>,
);

#[cfg(feature = "loader-test")]
async fn execute(
    link: &mut impl ram::Wire,
    job: Job,
    selected: serial::Selection,
) -> Result<String> {
    if let Some(step) = job.1 {
        *job.0.borrow_mut() = Some(selected);
        return step.run(link).await;
    }
    let transport = |e| {
        assert_eq!(e, firmware_image::update::Error::Transport);
        "Transport".to_string()
    };
    link.exchange("test-no-reply", &mut [])
        .await
        .map_err(transport)?;
    let mut normal = [0; 2];
    link.exchange("N#", &mut normal).await.map_err(transport)?;
    assert_eq!(&normal, b"\n\r");
    let version = link.version().await.map_err(transport)?;
    assert_eq!(
        version.strip_suffix(b"\n\r").unwrap_or(&version),
        b"v2.20 Mar 27 2019 10:04:47 [ctrl]"
    );
    let mut block = [0; 500];
    link.exchange("R00004000,000001f4#", &mut block)
        .await
        .map_err(transport)?;
    assert_eq!(block, image().bytes[..500]);
    *job.0.borrow_mut() = Some(selected);
    Ok("All replies matched".to_owned())
}

fn image() -> Image {
    let mut bytes = vec![0; 8192];
    bytes[..4].copy_from_slice(&0x2001_fff8u32.to_le_bytes());
    for i in 1..152 {
        if !matches!(i, 7..=10 | 13) {
            bytes[i * 4..i * 4 + 4].copy_from_slice(&0x4261u32.to_le_bytes());
        }
    }
    let vectors = check_binary(&bytes).unwrap();
    Image {
        address: APPLICATION.start,
        bytes,
        vectors,
    }
}

// Exact read-only transcript. Reject any other command, including attempts
// to read outside the single synthetic application block.
#[wasm_bindgen]
pub fn reply(command: &str, mode: &str) -> Vec<u8> {
    match command {
        #[cfg(feature = "loader-test")]
        "test-no-reply" => Vec::new(),
        "N#" if mode == "surplus" => b"\n\rX".to_vec(),
        "N#" => b"\n\r".to_vec(),
        "w41002018,#" => 0x6006_0306u32.to_le_bytes().to_vec(),
        "V#" if mode == "bare" => b"v2.20 Mar 27 2019 10:04:47 [ctrl]".to_vec(),
        "V#" => b"v2.20 Mar 27 2019 10:04:47 [ctrl]\n\r".to_vec(),
        "w41004008,#" => 0x8006_0200u32.to_le_bytes().to_vec(),
        "h41004012,#" => 0x0d11u16.to_le_bytes().to_vec(),
        "w4100402c,#" => 0x0003_0100u32.to_le_bytes().to_vec(),
        "w41004018,#" => 0xffff_fffcu32.to_le_bytes().to_vec(),
        _ => {
            let app = image();
            for (i, chunk) in app.bytes.chunks(500).enumerate() {
                let addr = app.address as usize + i * 500;
                if command == format!("R{addr:08x},{:08x}#", chunk.len()) {
                    let mut data = chunk.to_vec();
                    if mode == "mismatch" {
                        data[0] ^= 1;
                    }
                    return data;
                }
            }
            panic!("Unexpected loader command {command}");
        }
    }
}

#[wasm_bindgen]
extern "C" {
    fn install(kind: &str, mode: &str);
    fn verify(opened: bool, reports: usize);
}

async fn keyboard() -> Result<()> {
    let mut link = hid::open(hid::request()?, None).await?;
    let response = (&mut link).exchange([0xd0; 32]).await;
    link.close().await;
    assert_eq!(response?, [0x73; 32]);
    Ok(())
}

#[cfg(not(feature = "loader-test"))]
#[wasm_bindgen]
pub async fn exercise_probe() {
    let app = image();
    for (mode, expected, count) in [
        ("normal", "", 24),
        ("bare", "", 24),
        ("wrong", "SAM-BA", 0),
        ("surplus", "length", 1),
        ("mismatch", "Mismatch(16384)", 8),
        ("no_reply", "timed out", 1),
        ("pending_write", "timed out", 1),
    ] {
        install("serial", mode);
        let result = serial::check(&app, &app.bytes).await;
        if expected.is_empty() {
            assert_eq!(result.unwrap().backup_bytes, app.bytes.len());
        } else {
            assert!(result.unwrap_err().contains(expected), "{mode}");
        }
        verify(count != 0, count);
    }
}

#[wasm_bindgen]
pub async fn exercise() {
    for mode in [
        "missing",
        "insecure",
        "revoked",
        "wrong",
        "standard_only",
        "ambiguous",
    ] {
        install("hid", mode);
        assert!(hid::available().await.is_none(), "{mode}");
        verify(false, 0);
    }
    install("hid", "inactive");
    let paired = hid::available().await.unwrap();
    verify(false, 0);
    install("hid", "replacement");
    assert!(
        hid::open(hid::granted().unwrap(), Some(&paired))
            .await
            .is_err()
    );
    verify(false, 0);
    #[cfg(feature = "loader-test")]
    for (mode, expected, count) in [
        ("normal", "", 4),
        ("bare", "", 4),
        ("wrong", "SAM-BA", 0),
        ("surplus", "Transport", 2),
        ("disconnect", "Transport", 2),
        ("no_reply", "Transport", 2),
        ("pending_write", "Transport", 1),
        ("reject", "Transport", 1),
    ] {
        install("serial", mode);
        let result = serial::update(Job::default(), None).await;
        if expected.is_empty() {
            assert_eq!(result.unwrap(), "All replies matched");
        } else {
            assert!(result.unwrap_err().contains(expected), "{mode}");
        }
        verify(count != 0, count);
    }
    #[cfg(feature = "loader-test")]
    for mode in ["reopen", "changed_port", "unplugged"] {
        install("serial", mode);
        let first = Job::default();
        let saved = first.0.clone();
        serial::update(first, None).await.unwrap();
        let port = saved.borrow_mut().take().unwrap();
        let result = serial::update(Job::default(), Some(port)).await;
        match mode {
            "reopen" => assert_eq!(result.unwrap(), "All replies matched"),
            "changed_port" => assert!(result.unwrap_err().contains("SAM-BA")),
            _ => assert!(result.unwrap_err().contains("NetworkError")),
        }
        verify(true, if mode == "reopen" { 8 } else { 4 });
    }
    for (mode, expected, count) in [
        ("composite", "", 1),
        ("opened", "", 1),
        ("insecure", "HTTPS", 0),
        ("inactive", "chooser", 0),
        ("missing", "support", 0),
        ("denied", "blocked", 0),
        ("cancelled", "No keyboard", 0),
        ("wrong", "no Drop CTRL", 0),
        ("standard_only", "no Drop CTRL", 0),
        ("ambiguous", "More than one", 0),
        ("reject", "Unable to reach", 1),
        ("no_reply", "timed out", 1),
        ("pending_write", "timed out", 1),
    ] {
        install("hid", mode);
        let result = keyboard().await;
        if expected.is_empty() {
            result.unwrap();
        } else {
            assert!(result.unwrap_err().contains(expected), "{mode}");
        }
        verify(count != 0, count);
    }
}

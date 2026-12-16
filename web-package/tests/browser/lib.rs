//! Test-only WASM entry points. Compile the same WebHID and Web Serial files
//! as the app, without opening a window or connecting to any physical device.
use firmware_image::{
    Image,
    drop_ctrl_v1::{APPLICATION, check_binary},
    samba::Error,
};
use wasm_bindgen::prelude::*;

type Result<T> = std::result::Result<T, String>;
type Packet = [u8; 32];
const RAW_USAGE_PAGE: u16 = 0xff60;
const RAW_USAGE: u16 = 0x61;
trait Transport {
    async fn exchange(&mut self, packet: Packet) -> Result<Packet>;
}
fn reason(e: Error) -> String {
    format!("{e:?}")
}
#[allow(dead_code)]
#[path = "../../../configurator/src/web_hid.rs"]
mod hid;
#[path = "../../../configurator/src/loader_web.rs"]
mod serial;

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
        "N#" if mode == "surplus" => b"\n\rX".to_vec(),
        "N#" => b"\n\r".to_vec(),
        "w41002018,#" => 0x6006_0306u32.to_le_bytes().to_vec(),
        "V#" if mode == "bare" => b"v2.18Jun 22 2018 17:28:08".to_vec(),
        "V#" => b"v2.18Jun 22 2018 17:28:08\n\r".to_vec(),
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
    let mut link = hid::open(hid::request()?).await?;
    let response = (&mut link).exchange([0xd0; 32]).await;
    link.close().await;
    assert_eq!(response?, [0x73; 32]);
    Ok(())
}

#[wasm_bindgen]
pub async fn exercise() {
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

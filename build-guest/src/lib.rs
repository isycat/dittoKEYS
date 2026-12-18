//! The app only exchanges source bytes and a checked ARM image with the guest.
//! Neither filenames nor process arguments are supplied by the editor.
#![forbid(unsafe_code)]
use firmware_image::drop_ctrl_v1;
pub const LIMIT: usize = 64 * 1024;
pub fn request(source: &str, via: bool) -> Result<Vec<u8>, String> {
    if source.is_empty() || source.len() > LIMIT || source.contains('\0') {
        return Err("Supply 1–65536 bytes of Rust source.".into());
    }
    let mut payload = b"DKB1".to_vec();
    payload.push(via as u8);
    payload.extend_from_slice(source.as_bytes());
    Ok(payload)
}
pub fn parse(input: &[u8]) -> Result<(&str, bool), String> {
    let Some((head, body)) = input.split_at_checked(5) else {
        return Err("Missing request header".into());
    };
    if &head[..4] != b"DKB1"
        || head[4] > 1
        || body.is_empty()
        || body.len() > LIMIT
        || body.contains(&0)
    {
        return Err("Invalid build request".into());
    }
    Ok((
        std::str::from_utf8(body).map_err(|_| "Invalid UTF-8")?,
        head[4] == 1,
    ))
}
pub fn response(result: Result<Vec<u8>, String>) -> Vec<u8> {
    let mut bytes = b"DKR1".to_vec();
    match result {
        Ok(image) => {
            bytes.push(0);
            bytes.extend(image);
        }
        Err(message) => {
            bytes.push(1);
            bytes.extend(message.bytes().take(LIMIT));
        }
    }
    bytes
}
pub fn verify(reply: &[u8]) -> Result<Vec<u8>, String> {
    let Some((head, data)) = reply.split_at_checked(5) else {
        return Err("Missing response header".into());
    };
    if &head[..4] != b"DKR1" {
        return Err("Unrecognized build response".into());
    }
    match head[4] {
        0 => {
            drop_ctrl_v1::check_binary(data).map_err(|err| err.to_string())?;
            Ok(data.to_vec())
        }
        1 if data.len() <= LIMIT => Err(String::from_utf8_lossy(data).into_owned()),
        _ => Err("Invalid build response".into()),
    }
}

// CheerpX reuses the same response path across invocations. Bind the
// request and reply to a single browser build, including compiler errors.
const PREFIX: usize = 16;
pub const BROWSER_REQUEST_LIMIT: usize = PREFIX + 5 + LIMIT;

/// Older i686 images use untagged files. Reject them during packaging,
/// before a browser has downloaded or cached a mismatched compiler.
pub fn prepared_marker(triple: &str) -> &str {
    match triple {
        "i686-unknown-linux-gnu" => "i686-unknown-linux-gnu browser-id-v1",
        other => other,
    }
}
pub const BROWSER_REPLY_LIMIT: usize =
    PREFIX + 5 + (drop_ctrl_v1::APPLICATION.end - drop_ctrl_v1::APPLICATION.start) as usize;

fn envelope(id: [u8; PREFIX], bytes: &[u8]) -> Result<Vec<u8>, String> {
    if id == [0; PREFIX] {
        return Err("Missing browser build ID.".into());
    }
    let mut packet = Vec::with_capacity(PREFIX + bytes.len());
    packet.extend_from_slice(&id);
    packet.extend_from_slice(bytes);
    Ok(packet)
}

/// Generate a fresh nonzero ID in the browser for every invocation.
pub fn browser_request(id: [u8; PREFIX], request: &[u8]) -> Result<Vec<u8>, String> {
    parse(request)?;
    envelope(id, request)
}

pub fn browser_handle(
    input: &[u8],
    compile: impl FnOnce(&str, bool) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let Some((&id, bytes)) = input.split_first_chunk::<PREFIX>() else {
        return Err("Missing browser build ID.".into());
    };
    if id == [0; PREFIX] {
        return Err("Missing browser build ID.".into());
    }
    let (source, via) = parse(bytes)?;
    let result = compile(source, via).and_then(|image| {
        drop_ctrl_v1::check_binary(&image).map_err(|e| e.to_string())?;
        Ok(image)
    });
    envelope(id, &response(result))
}

/// Check the ID before interpreting any firmware bytes or diagnostics.
pub fn browser_payload(id: [u8; PREFIX], reply: &[u8]) -> Result<&[u8], String> {
    if id == [0; PREFIX] || !reply.starts_with(&id) {
        return Err("Browser build response does not match this request.".into());
    }
    if reply.len() > BROWSER_REPLY_LIMIT {
        return Err("Browser build response is too large.".into());
    }
    let payload = &reply[PREFIX..];
    match payload {
        [b'D', b'K', b'R', b'1', 0, image @ ..] if !image.is_empty() => Ok(payload),
        [b'D', b'K', b'R', b'1', 1, error @ ..] if error.len() <= LIMIT => Ok(payload),
        _ => Err("Invalid browser build response.".into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn verify_browser(id: [u8; 16], reply: &[u8]) -> Result<Vec<u8>, String> {
        verify(browser_payload(id, reply)?)
    }
    #[test]
    fn only_source_and_profile() {
        for flag in [false, true] {
            let bytes = request("// å", flag).unwrap();
            assert_eq!(parse(&bytes).unwrap(), ("// å", flag));
        }
        assert!(request(&"a".repeat(LIMIT + 1), true).is_err());
        assert!(parse(b"DKB1\x02test").is_err());
        assert!(parse(b"DKB1\x00\xff").is_err());
        assert!(parse(b"DKB1").is_err());
    }
    #[test]
    fn invalid_output_never_becomes_firmware() {
        assert_eq!(
            verify(&response(Err("compiler failed".into()))).unwrap_err(),
            "compiler failed"
        );
        assert!(verify(&response(Ok(vec![0; 4096]))).is_err());
        assert!(verify(&[0; 2]).is_err());
    }

    #[test]
    fn browser_ids_bind_images_and_errors_to_the_current_build() {
        let id = [1; 16];
        let other = [2; 16];
        let request = request("// å", true).unwrap();
        let packet = browser_request(id, &request).unwrap();
        assert_eq!(&packet[..16], &id);
        assert_eq!(&packet[16..], request);
        // A structurally valid synthetic application with a shared default handler.
        let mut image = vec![0; BROWSER_REPLY_LIMIT - 21];
        image[..4].copy_from_slice(&0x2001_fff8u32.to_le_bytes());
        for i in 1..152 {
            if !matches!(i, 7..=10 | 13) {
                image[4 * i..4 * i + 4].copy_from_slice(&0x4261u32.to_le_bytes());
            }
        }
        let reply = browser_handle(&packet, |src, via| {
            assert_eq!((src, via), ("// å", true));
            Ok(image.clone())
        })
        .unwrap();
        assert_eq!(reply.len(), BROWSER_REPLY_LIMIT);
        assert_eq!(verify_browser(id, &reply).unwrap(), image);
        assert!(verify_browser(other, &reply).is_err());
        assert!(verify_browser(id, &reply[16..]).is_err());
        assert!(verify(&reply).is_err());
        assert_eq!(verify(&reply[16..]).unwrap(), image);
        let error = browser_handle(&packet, |_, _| Err("compiler failed".into())).unwrap();
        assert_eq!(verify_browser(id, &error).unwrap_err(), "compiler failed");
        assert_ne!(
            verify_browser(other, &error).unwrap_err(),
            "compiler failed"
        );
    }

    #[test]
    fn reject_invalid_browser_envelopes_before_compilation_or_delivery() {
        let id = [1; 16];
        let request = request(&"a".repeat(LIMIT), false).unwrap();
        assert!(browser_request([0; 16], &request).is_err());
        assert!(browser_request(id, b"DKR1").is_err());
        let mut packet = browser_request(id, &request).unwrap();
        assert_eq!(packet.len(), BROWSER_REQUEST_LIMIT);
        let bad_image = browser_handle(&packet, |_, _| Ok(vec![0; 4096])).unwrap();
        assert!(verify_browser(id, &bad_image).is_err());
        packet.push(0x61);
        assert!(browser_handle(&packet, |_, _| panic!()).is_err());
        packet.pop();
        packet[..16].fill(0);
        for input in [&packet[..], &packet[..15], &request] {
            assert!(browser_handle(input, |_, _| panic!()).is_err());
        }
        assert!(verify_browser([0; 16], &packet).is_err());
        assert!(verify_browser(id, &id).is_err());
        assert!(verify_browser(id, &vec![1; BROWSER_REPLY_LIMIT + 1]).is_err());
    }
}

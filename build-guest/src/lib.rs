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
#[cfg(test)]
mod tests {
    use super::*;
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
}

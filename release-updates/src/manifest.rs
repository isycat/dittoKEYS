//! What `update.json` says of a release, and whether its maker said it:
//!
//! ```text
//! {"program":"dittokeys","version":"1.4.0","files":{"windows-x64":
//!   {"name":"dittoKEYS.exe","size":123,"sha256":"…","signature":"…"}}}
//! ```
use crate::{Problem, Version, updater::Failure};
use base64::{Engine, prelude::BASE64_STANDARD};
use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};
use serde_json::Value;

pub(crate) const NAME: &str = "update.json";
/// A larger file than any program is a mistake.
const MOST_BYTES: u64 = 1 << 30;

/// One file of a release for one system, whose signature was checked.
#[derive(Clone, Debug)]
pub(crate) struct ReleaseFile {
    pub version: Version,
    pub tag: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

/// What is signed of a file. It names the program, the version and the
/// system too, so nothing signed for one passes for another.
pub(crate) fn signed_text(
    program: &str,
    version: &str,
    system: &str,
    name: &str,
    size: u64,
    sha256: &str,
) -> String {
    format!("toolkit-release\n{program}\n{version}\n{system}\n{name}\n{size}\n{sha256}")
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A public key from its two coordinates, 128 hex digits.
pub(crate) fn public_key(text: &str) -> Option<VerifyingKey> {
    if text.len() != 128 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut point = vec![4];
    for at in (0..128).step_by(2) {
        point.push(u8::from_str_radix(&text[at..at + 2], 16).ok()?);
    }
    VerifyingKey::from_sec1_bytes(&point).ok()
}

pub(crate) fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// The file for `system` in the manifest of the release `tag`; none where
/// the release has none for it.
pub(crate) fn file(
    json: &[u8],
    program: &str,
    version: &Version,
    tag: &str,
    system: &str,
    keys: &[String],
) -> Result<Option<ReleaseFile>, Failure> {
    let damaged = |why: &str| Failure::new(Problem::Damaged, why);
    let whole: Value =
        serde_json::from_slice(json).map_err(|_| damaged("the manifest cannot be read"))?;
    let said = whole["version"].as_str().unwrap_or_default();
    if whole["program"].as_str() != Some(program) || Version::parse(said).as_ref() != Some(version)
    {
        return Err(damaged("the manifest is another program's or version's"));
    }
    let Some(file) = whole["files"].get(system) else {
        return Ok(None);
    };
    let text = |name: &str| file[name].as_str().unwrap_or_default();
    let (name, sha256) = (text("name"), text("sha256").to_ascii_lowercase());
    let size = file["size"].as_u64().unwrap_or(0);
    let signed = signed_text(program, said, system, name, size, &sha256);
    let known = BASE64_STANDARD
        .decode(text("signature"))
        .ok()
        .and_then(|bytes| Signature::from_slice(&bytes).ok())
        .is_some_and(|signature| {
            keys.iter()
                .filter_map(|key| public_key(key))
                .any(|key| key.verify(signed.as_bytes(), &signature).is_ok())
        });
    if !known {
        return Err(damaged("it is not signed with a key this program knows"));
    }
    if !(1..=MOST_BYTES).contains(&size) || !plain_name(name) {
        return Err(damaged("it names a file it cannot have"));
    }
    Ok(Some(ReleaseFile {
        version: version.clone(),
        tag: tag.into(),
        name: name.into(),
        size,
        sha256,
    }))
}

/// The releases over `than` in a page of what GitHub lists, each with its
/// tag, and how many the page lists.
pub(crate) fn newer(json: &[u8], than: &Version) -> Option<(Vec<(Version, String)>, usize)> {
    let listed: Vec<Value> = serde_json::from_slice(json).ok()?;
    let found = listed
        .iter()
        .filter_map(|release| {
            let flag = |name: &str| release[name].as_bool() == Some(true);
            let tag = release["tag_name"].as_str()?;
            // A release still being made has no manifest yet.
            let whole = release["assets"]
                .as_array()?
                .iter()
                .any(|asset| asset["name"] == NAME);
            let version = Version::of_tag(tag)?;
            (whole && !flag("draft") && !flag("prerelease") && version > *than)
                .then(|| (version, tag.to_owned()))
        })
        .collect();
    Some((found, listed.len()))
}

#[test]
fn the_built_in_keys_are_two_points_on_the_curve() {
    assert!(crate::KEYS.iter().all(|key| public_key(key).is_some()));
    assert_ne!(crate::KEYS[0], crate::KEYS[1]);
}

/// Signatures the other programs' release tool made, with a throwaway key.
/// One has the high half's `s`, which some checks refuse.
#[test]
fn signatures_of_the_other_programs_tool_are_known() {
    let key = "fe3c169b4f8078f6f13ee5dc52e8389b71c5022734dc6566c923db46b1b55858fbb3aa4daba6e8ee4853836c27e61597e27d70a8ff54d0046cb5facfe508de20".to_owned();
    for signature in [
        "O7vbB0Vd0D2z3ed4hnyHVBrtbTAaUHTd9mHyOJQhcTtYyCXjbCoZsj9cClvGcDIq7MkaORd0UnnvFcO9+1aoRg==",
        "rRhgUUhsJg3Qk5ad1yYTw9o/T9wlwnJIHfSYPWkzuYP22O5FIYwDmBsouJAQ4rimnui+yQihgA45aSEz123DXg==",
    ] {
        let json = format!(
            r#"{{"program":"sample","version":"1.4.0","files":{{"windows-x64":{{"name":"sample.exe","size":123,"sha256":"{}","signature":"{signature}"}}}}}}"#,
            "ab".repeat(32)
        );
        let read = |program, system| {
            file(
                json.as_bytes(),
                program,
                &Version::parse("1.4").unwrap(),
                "release-1.4.0",
                system,
                std::slice::from_ref(&key),
            )
        };
        assert_eq!(read("sample", "windows-x64").unwrap().unwrap().size, 123);
        assert!(read("sample", "linux-x64").unwrap().is_none());
        assert!(read("other", "windows-x64").is_err());
    }
}

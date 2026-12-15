//! Offline distribution assets from the developer build matrix.
#[cfg(bundled)]
pub fn via_only() -> Option<(&'static [u8], &'static str)> {
    Some((
        include_bytes!(concat!(env!("OUT_DIR"), "/via-isycat.bin")),
        include_str!(concat!(env!("OUT_DIR"), "/both-via.json")),
    ))
}
#[cfg(not(bundled))]
pub fn via_only() -> Option<(&'static [u8], &'static str)> {
    None
}

#[cfg(all(test, bundled))]
#[test]
fn matching_distribution() {
    let (via, definition) = via_only().unwrap();
    let (combined, shared) = get(true).unwrap();
    let (native, none) = get(false).unwrap();
    assert!(none.is_none() && shared == Some(definition));
    assert!(native != via && combined != via && native != combined);
    for section in 0..5 {
        let doc = isycat::descriptor(section).unwrap().as_bytes();
        for image in [native, combined] {
            assert!(
                image.windows(doc.len()).any(|bytes| bytes == doc),
                "stale firmware descriptor {section}"
            );
        }
    }
}
#[cfg(bundled)]
pub fn get(via: bool) -> Option<(&'static [u8], Option<&'static str>)> {
    if via {
        Some((
            include_bytes!(concat!(env!("OUT_DIR"), "/both-isycat.bin")),
            Some(include_str!(concat!(env!("OUT_DIR"), "/both-via.json"))),
        ))
    } else {
        Some((
            include_bytes!(concat!(env!("OUT_DIR"), "/native-isycat.bin")),
            None,
        ))
    }
}
#[cfg(not(bundled))]
pub fn get(_: bool) -> Option<(&'static [u8], Option<&'static str>)> {
    None
}

//! Offline distribution assets from the developer build matrix.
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

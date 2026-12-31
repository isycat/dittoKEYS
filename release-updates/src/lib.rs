//! New versions of a program from its own signed GitHub releases. The format,
//! the keys and the order of things are those of ditto's other programs.
//!
//! Every call waits for the disk or the network, so none belongs on the
//! interface's thread. Whatever goes wrong, the program that runs stays in
//! its place and goes on.
mod manifest;
mod place;
#[cfg(feature = "sign")]
pub mod sign;
mod updater;
mod version;
mod web;

pub use place::{Place, directory};
pub use updater::{Problem, Source, Update, Updater};
pub use version::Version;

/// The public halves of the keys releases are signed with: the one in use,
/// and the next, which signs nothing until it takes the first one's place.
pub const KEYS: [&str; 2] = [
    "c1cc4d8b45b4153ebb9039b44fd5c026ae516e9f71cd8a38fe4a690922470ad89d6e60d3b7931980834b498fe91dd3b1af56f8b31595f1639e8bcd3cf397060e",
    "fa41a08a9362dfa21719d7f3c6a22cf598a2a025ffc196a0b66b5db580cdbea392bd444099f9a9ca841c3118e37f9c2846b693b61325e2fd842b358dd7cec6df",
];

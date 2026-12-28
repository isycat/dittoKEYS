//! Personal bindings layered over the shared AK820 Pro board.
#![no_std]
#![forbid(unsafe_code)]
use ak820_pro::{board::Map, legacy};

#[allow(dead_code, clippy::large_const_arrays)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/map.rs"));
}

pub static DEFAULT: Map = legacy::editor_defaults(generated::DEFAULT);
pub const ENCODER: legacy::Turns = legacy::editor_turns(generated::ENCODER);

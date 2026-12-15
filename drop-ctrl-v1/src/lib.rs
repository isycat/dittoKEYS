#![no_std]
pub const BOARD: &str = include_str!("../board.yaml");
pub const LAYOUT: &str = include_str!("../hardware_layout.yaml");
include!(concat!(env!("OUT_DIR"), "/map.rs"));
pub const FEATURES: &str = include_str!("../features.yaml");

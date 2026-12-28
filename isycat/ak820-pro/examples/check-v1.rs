#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

#[cfg(target_os = "none")]
mod linked;
#[cfg(target_os = "none")]
const PANEL: ak820_pro::lcd::Revision = ak820_pro::lcd::Revision::V1;

#[cfg(not(target_os = "none"))]
fn main() {
    eprintln!("Cross-link this check for thumbv6m-none-eabi.");
}

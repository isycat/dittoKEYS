//! Test-only entry points for the production browser recovery store.
use wasm_bindgen::prelude::*;

#[path = "../../../configurator/src/loader_backup.rs"]
mod storage;

#[wasm_bindgen]
pub async fn save_backup(id: u8, record: Vec<u8>) -> Result<Vec<u8>, JsValue> {
    storage::save([id; 16], &record).await.map_err(Into::into)
}

#[wasm_bindgen]
pub async fn next_backup(id: u8, record: Vec<u8>) -> Result<Vec<u8>, JsValue> {
    storage::save_next([id; 16], &record).await.map_err(Into::into)
}

#[wasm_bindgen]
pub async fn load_backup(id: u8) -> Result<Vec<u8>, JsValue> {
    storage::load([id; 16]).await.map_err(Into::into)
}

#[wasm_bindgen]
pub fn backup_limit() -> usize {
    firmware_image::update::MAX_RECORD_BYTES
}

use js_sys::{Function, Uint8Array};
use wasm_bindgen::prelude::*;
#[wasm_bindgen]
pub fn engine_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[wasm_bindgen]
pub fn inspect_file(length: &str, read: &Function) -> Result<String, JsValue> {
    let len = length
        .parse::<u64>()
        .map_err(|_| JsValue::from_str("invalid length"))?;
    let result = diskotter_inspect::inspect(len, |off, n| {
        let val = read
            .call2(
                &JsValue::NULL,
                &off.to_string().into(),
                &JsValue::from_f64(n as f64),
            )
            .ok()?;
        let b = val.dyn_into::<Uint8Array>().ok()?;
        (b.length() as usize == n).then(|| b.to_vec())
    });
    serde_json::to_string(&result.report).map_err(|_| JsValue::from_str("report failed"))
}

#[wasm_bindgen]
pub fn fast_start(data: &[u8]) -> Result<Vec<u8>, JsValue> {
    diskotter_inspect::remux::fast_start(data).ok_or_else(|| JsValue::from_str("ineligible"))
}

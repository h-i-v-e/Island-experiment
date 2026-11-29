//! Owned, additive town and cart-track decoration marker report.
use super::{Island, c_char, coastal_town::error};
use crate::terrain::road_decorations::Request;
use std::{
    ffi::{CStr, CString},
    ptr,
};

/// Plan markers after installing streets, tracks, bridges, and fields.
/// Release the returned allocation with `FreeCoastalTownJson`.
///
/// # Safety
/// The caller must supply a live shared island and readable NUL-terminated UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PrepareCoastalRoadDecorations(
    handle: *const Island,
    json: *const c_char,
) -> *mut c_char {
    let (Some(island), false) = (unsafe { handle.as_ref() }, json.is_null()) else {
        error("road decorations require a live island and a request");
        return ptr::null_mut();
    };
    let bytes = unsafe { CStr::from_ptr(json) }.to_bytes();
    match prepare(island, bytes) {
        Ok(json) => {
            error("");
            json.into_raw()
        }
        Err(reason) => {
            error(&reason);
            ptr::null_mut()
        }
    }
}

fn prepare(island: &Island, bytes: &[u8]) -> Result<CString, String> {
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("road decoration request exceeds 16 MiB".into());
    }
    let request: Request = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let plan = island.plan_road_decorations(&request)?;
    let json = serde_json::to_vec(&plan).map_err(|e| e.to_string())?;
    CString::new(json).map_err(|e| e.to_string())
}

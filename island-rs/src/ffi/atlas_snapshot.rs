use super::{
    Island, c_char, c_void, island_ref, prepared_snapshot::snapshot_request, snapshot_error_status,
};

/// Installs the sidecar before any worker can request an atlas or terrain mesh.
///
/// # Safety
/// The caller must exclusively own a live island for this entire call. The
/// NUL-terminated UTF-8 path and key must remain readable until it returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LoadMotuAtlasSnapshot(
    handle: *mut c_void,
    path: *const c_char,
    key: *const u8,
    key_length: i32,
) -> i32 {
    let Some((path, key)) = (unsafe { snapshot_request(path, key, key_length) }) else {
        return 1;
    };
    // SAFETY: the preparation owner has not yet published this island.
    let Some(island) = (unsafe { handle.cast::<Island>().as_mut() }) else {
        return 1;
    };
    island
        .load_atlas_snapshot(path, key)
        .map_or_else(|error| snapshot_error_status(&error), |()| 0)
}

/// Borrows the completed atlases without taking ownership of the island.
///
/// # Safety
/// The live island, NUL-terminated UTF-8 path and key must remain readable
/// and unmodified until this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SaveMotuAtlasSnapshot(
    handle: *const c_void,
    path: *const c_char,
    key: *const u8,
    key_length: i32,
) -> i32 {
    let Some((path, key)) = (unsafe { snapshot_request(path, key, key_length) }) else {
        return 1;
    };
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return 1;
    };
    island
        .save_atlas_snapshot(path, key)
        .map_or_else(|error| snapshot_error_status(&error), |()| 0)
}

#[cfg(test)]
mod tests {
    use std::{ffi::CString, fs, ptr};

    use super::*;
    use crate::ForestOptions;

    #[test]
    fn sidecar_load_requires_an_uninitialized_island_and_matching_key() {
        let file = std::env::temp_dir().join(format!("motu-atlas-ffi-{}", std::process::id()));
        let path = CString::new(file.to_str().unwrap()).unwrap();
        let path = path.as_ptr();
        let key = [0xd3; 32];
        let source = Island::atlas_snapshot_fixture();
        let source = (&raw const source).cast();
        let mut destination = Island::shared_forest_fixture(ForestOptions::default());
        let handle = (&raw mut destination).cast();

        // SAFETY: the source is read-only, and nothing else uses the destination
        // while it receives its atlas cache. Both islands outlive every call.
        unsafe {
            assert_eq!(
                LoadMotuAtlasSnapshot(ptr::null_mut(), path, key.as_ptr(), 32),
                1
            );
            assert_eq!(SaveMotuAtlasSnapshot(source, path, key.as_ptr(), 31), 1);
            assert_eq!(LoadMotuAtlasSnapshot(handle, path, key.as_ptr(), 32), 2);
            assert_eq!(SaveMotuAtlasSnapshot(source, path, key.as_ptr(), 32), 0);
            assert_eq!(LoadMotuAtlasSnapshot(handle, path, [0; 32].as_ptr(), 32), 3);
            assert_eq!(LoadMotuAtlasSnapshot(handle, path, key.as_ptr(), 32), 0);
            assert_ne!(LoadMotuAtlasSnapshot(handle, path, key.as_ptr(), 32), 0);
        }
        fs::remove_file(file).unwrap();
    }
}

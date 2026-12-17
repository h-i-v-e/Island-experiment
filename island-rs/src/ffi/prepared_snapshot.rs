use std::{ffi::CStr, path::Path};

use super::{Island, c_char, c_void, island_ref, length_i32, snapshot_error_status};

#[derive(Default)]
#[repr(C)]
pub struct PreparedSnapshot {
    island: *mut c_void,
    town: *mut c_void,
    data: *const u8,
    length: i32,
}

/// Both buffers must stay readable until the snapshot operation returns.
pub(super) unsafe fn snapshot_request<'a>(
    path: *const c_char,
    key: *const u8,
    key_length: i32,
) -> Option<(&'a Path, &'a [u8; 32])> {
    if path.is_null() || key_length != 32 {
        return None;
    }
    // SAFETY: the managed path is NUL-terminated UTF-8 and the key is pinned.
    let path = unsafe { CStr::from_ptr(path) }.to_str().ok()?;
    let key = unsafe { key.cast::<[u8; 32]>().as_ref() }?;
    (!path.is_empty()).then_some((Path::new(path), key))
}

/// Borrows the island, key and opaque managed payload for this call only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SavePreparedMotuSnapshot(
    handle: *const c_void,
    path: *const c_char,
    key: *const u8,
    key_length: i32,
    town: *const u8,
    town_length: i32,
) -> i32 {
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return 1;
    };
    let Some((path, key)) = (unsafe { snapshot_request(path, key, key_length) }) else {
        return 1;
    };
    let Ok(length) = usize::try_from(town_length) else {
        return 1;
    };
    let town = if length == 0 {
        &[]
    } else if town.is_null() || length > Island::MAX_TOWN_BYTES {
        return 1;
    } else {
        // SAFETY: managed storage stays pinned for the duration of this call.
        unsafe { std::slice::from_raw_parts(town, length) }
    };
    island
        .save_prepared_snapshot(path, key, town)
        .map_or_else(|error| snapshot_error_status(&error), |()| 0)
}

/// On success release the island with `ReleaseMotu` and the independent town
/// buffer with `ReleasePreparedTown` after copying it. Uses `SaveMotuSnapshot` statuses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LoadPreparedMotuSnapshot(
    path: *const c_char,
    key: *const u8,
    key_length: i32,
    output: *mut PreparedSnapshot,
) -> i32 {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return 1;
    };
    *output = PreparedSnapshot::default();
    let Some((path, key)) = (unsafe { snapshot_request(path, key, key_length) }) else {
        return 1;
    };
    let (island, town) = match Island::load_prepared_snapshot(path, key) {
        Ok(snapshot) => snapshot,
        Err(error) => return snapshot_error_status(&error),
    };
    output.island = Box::into_raw(Box::new(island)).cast();
    if !town.is_empty() {
        output.data = town.as_ptr();
        output.length = length_i32(town.len());
        output.town = Box::into_raw(Box::new(town)).cast();
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReleasePreparedTown(town: *mut c_void) {
    if !town.is_null() {
        // SAFETY: this is the unchanged owner from LoadPreparedMotuSnapshot, released once.
        drop(unsafe { Box::from_raw(town.cast::<Vec<u8>>()) });
    }
}

#[cfg(test)]
mod tests {
    use std::{ffi::CString, fs, ptr};

    use super::*;
    use crate::{ForestOptions, ffi::ReleaseMotu};

    const KEY: [u8; 32] = [0x8a; 32];

    #[test]
    fn invalid_arguments_leave_no_owned_outputs() {
        let mut output = PreparedSnapshot {
            length: 1,
            ..PreparedSnapshot::default()
        };
        let island = Island::shared_forest_fixture(ForestOptions::default());
        let handle = (&raw const island).cast();
        let path = c"unused".as_ptr();
        // SAFETY: rejected buffers are null or have invalid lengths, checked before use.
        unsafe {
            for length in [-1, 0, 31, 33] {
                assert_eq!(
                    LoadPreparedMotuSnapshot(path, KEY.as_ptr(), length, &raw mut output),
                    1
                );
                assert_eq!(
                    SavePreparedMotuSnapshot(handle, path, KEY.as_ptr(), length, ptr::null(), 0),
                    1
                );
            }
            assert_eq!(
                LoadPreparedMotuSnapshot(path, ptr::null(), 32, &raw mut output),
                1
            );
            assert_eq!(
                LoadPreparedMotuSnapshot(path, KEY.as_ptr(), 32, ptr::null_mut()),
                1
            );
            for (town, length) in [
                (ptr::null(), 1),
                (KEY.as_ptr(), -1),
                (KEY.as_ptr(), i32::MAX),
            ] {
                assert_eq!(
                    SavePreparedMotuSnapshot(handle, path, KEY.as_ptr(), 32, town, length),
                    1
                );
            }
        }
        assert!(output.island.is_null() && output.town.is_null() && output.data.is_null());
        assert_eq!(output.length, 0);
    }

    #[test]
    fn town_and_island_have_independent_ownership() {
        let island = Island::shared_forest_fixture(ForestOptions::default());
        let handle = (&raw const island).cast();
        let file = std::env::temp_dir().join(format!("motu-prepared-ffi-{}", std::process::id()));
        let path = CString::new(file.to_str().unwrap()).unwrap();
        let mut output = PreparedSnapshot::default();
        let bytes = [0, 0xff, 0x41, 0x80, 0];
        // SAFETY: every input outlives its call. Successful exports are released once.
        unsafe {
            assert_eq!(
                LoadPreparedMotuSnapshot(path.as_ptr(), KEY.as_ptr(), 32, &raw mut output),
                2
            );
            assert_eq!(
                SavePreparedMotuSnapshot(
                    handle,
                    path.as_ptr(),
                    KEY.as_ptr(),
                    32,
                    bytes.as_ptr(),
                    5
                ),
                0
            );
            assert_eq!(
                LoadPreparedMotuSnapshot(path.as_ptr(), KEY.as_ptr(), 32, &raw mut output),
                0
            );
            assert!(!output.island.is_null() && !output.town.is_null());
            ReleaseMotu(output.island);
            assert_eq!(output.length, 5);
            assert!(!output.data.is_null());
            assert_eq!(std::slice::from_raw_parts(output.data, bytes.len()), bytes);
            ReleasePreparedTown(output.town);

            assert_eq!(
                SavePreparedMotuSnapshot(handle, path.as_ptr(), KEY.as_ptr(), 32, ptr::null(), 0),
                0
            );
            assert_eq!(
                LoadPreparedMotuSnapshot(path.as_ptr(), KEY.as_ptr(), 32, &raw mut output),
                0
            );
            assert_eq!(output.length, 0);
            assert!(output.town.is_null() && output.data.is_null());
            ReleasePreparedTown(output.town);
            ReleaseMotu(output.island);

            fs::write(&file, b"truncated").unwrap();
            assert_eq!(
                LoadPreparedMotuSnapshot(path.as_ptr(), KEY.as_ptr(), 32, &raw mut output),
                3
            );
            assert!(output.island.is_null() && output.town.is_null());
        }
        fs::remove_file(file).unwrap();
    }
}

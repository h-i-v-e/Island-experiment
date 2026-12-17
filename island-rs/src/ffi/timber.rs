use super::{Vec3, c_void};

#[unsafe(no_mangle)]
pub extern "C" fn GetTimberApiVersion() -> u32 {
    1
}

/// Prepare on a worker holding the resident island alive.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PrepareTimber(handle: *const c_void, divisions: u32) -> u8 {
    let island = unsafe { super::island_ref(handle) };
    u8::from(island.is_some_and(|island| island.prepare_timber(divisions)))
}

/// The caller supplies an independent output. A miss leaves it at zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TryGetNearestTimber(
    handle: *const c_void,
    divisions: u32,
    tile: u32,
    origin: Vec3,
    output: *mut Vec3,
) -> u8 {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return 0;
    };
    *output = Vec3::ZERO;
    let Some(island) = (unsafe { super::island_ref(handle) }) else {
        return 0;
    };
    let Some(position) = island.nearest_timber(divisions, tile, origin) else {
        return 0;
    };
    *output = position;
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::{null, null_mut};

    #[test]
    fn timber_abi_rejects_null_handles_null_outputs_and_unprepared_islands() {
        let island = crate::Island::shared_forest_fixture(crate::ForestOptions::default());
        let handle = (&raw const island).cast();
        let mut output = Vec3::ONE;
        assert_eq!(GetTimberApiVersion(), 1);
        // SAFETY: Null is permitted. The island and independent output outlive the calls.
        unsafe {
            assert_eq!(PrepareTimber(null(), 64), 0);
            assert_eq!(
                TryGetNearestTimber(null(), 64, 0, Vec3::ZERO, &raw mut output),
                0
            );
            assert_eq!(output, Vec3::ZERO);
            output = Vec3::ONE;
            assert_eq!(
                TryGetNearestTimber(handle, 64, 0, Vec3::ZERO, &raw mut output),
                0
            );
            assert_eq!(output, Vec3::ZERO);
            assert_eq!(PrepareTimber(handle, 64), 1);
            assert_eq!(
                TryGetNearestTimber(handle, 64, 0, Vec3::ZERO, null_mut()),
                0
            );
        }
    }
}

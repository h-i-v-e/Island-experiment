use super::{Vec3, c_void};

#[unsafe(no_mangle)]
pub extern "C" fn GetRiverBankApiVersion() -> u32 {
    1
}

/// Build only on a worker holding the resident island alive.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PrepareRiverBanks(handle: *const c_void, divisions: u32) -> u8 {
    let island = unsafe { super::island_ref(handle) };
    u8::from(island.is_some_and(|island| island.prepare_river_banks(divisions)))
}

/// The caller supplies an independent output. Missing, pending or retired
/// island data yields no candidate and never triggers synchronous preparation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TryGetNearestRiverBank(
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
    let Some(position) = island.nearest_river_bank(divisions, tile, origin) else {
        return 0;
    };
    *output = position;
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_handles_outputs_and_rivers_fail_cleanly() {
        assert_eq!(GetRiverBankApiVersion(), 1);
        let island = crate::Island::shared_forest_fixture(crate::ForestOptions::default());
        let handle = (&raw const island).cast();
        let mut out = Vec3::ONE;
        // SAFETY: null is permitted. The resident island and separate output
        // both outlive every call.
        unsafe {
            assert_eq!(PrepareRiverBanks(std::ptr::null(), 64), 0);
            assert_eq!(
                TryGetNearestRiverBank(std::ptr::null(), 64, 0, Vec3::ZERO, &raw mut out),
                0
            );
            assert_eq!(out, Vec3::ZERO);
            assert_eq!(PrepareRiverBanks(handle, 64), 1);
            assert_eq!(
                TryGetNearestRiverBank(handle, 64, 0, Vec3::ZERO, std::ptr::null_mut()),
                0
            );
            out = Vec3::ONE;
            assert_eq!(
                TryGetNearestRiverBank(handle, 64, 0, Vec3::ZERO, &raw mut out),
                0
            );
            assert_eq!(out, Vec3::ZERO);
        }
    }
}

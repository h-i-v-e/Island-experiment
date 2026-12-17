use super::{Vec2, Vec3, c_void};

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct NativeWildlifeCoast {
    nearest: Vec3,
    inland: Vec2,
    is_sea: u32,
}
const _: () = assert!(size_of::<NativeWildlifeCoast>() == 24);

#[unsafe(no_mangle)]
pub extern "C" fn GetWildlifeCoastApiVersion() -> u32 {
    1
}

/// Worker only. The caller retains the final, graded island throughout.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PrepareWildlifeCoast(handle: *const c_void) -> u8 {
    let Some(island) = (unsafe { super::island_ref(handle) }) else {
        return 0;
    };
    island.prepare_wildlife_coast();
    1
}

/// Caller retains the island and provides independent writable storage.
/// A ready section may know the side without finding shore inside the radius.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TryGetWildlifeCoast(
    handle: *const c_void,
    point: Vec3,
    radius_metres: f32,
    output: *mut NativeWildlifeCoast,
) -> u8 {
    let Some(output) = (unsafe { output.as_mut() }) else {
        return 0;
    };
    *output = NativeWildlifeCoast::default();
    let Some(island) = (unsafe { super::island_ref(handle) }) else {
        return 0;
    };
    let Some(sample) = island.wildlife_coast(point, radius_metres) else {
        return 0;
    };
    output.is_sea = u32::from(sample.is_sea);
    output.nearest = Vec3::splat(f32::INFINITY);
    if let Some((position, inland)) = sample.nearest {
        output.nearest = position.extend(0.0);
        output.inland = inland;
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_absent_and_known_without_shore_are_distinct() {
        let island = crate::Island::shared_forest_fixture(crate::ForestOptions::default());
        let handle = (&raw const island).cast();
        let point = Vec3::splat(0.32);
        let mut out = NativeWildlifeCoast::default();
        assert_eq!(GetWildlifeCoastApiVersion(), 1);
        // SAFETY: nulls are allowed and both island and output outlive the calls.
        unsafe {
            assert_eq!(PrepareWildlifeCoast(std::ptr::null()), 0);
            assert_eq!(TryGetWildlifeCoast(handle, point, 5., &raw mut out), 0);
            assert_eq!(PrepareWildlifeCoast(handle), 1);
            assert_eq!(
                TryGetWildlifeCoast(handle, point, 5., std::ptr::null_mut()),
                0
            );
            assert_eq!(TryGetWildlifeCoast(handle, point, 5., &raw mut out), 1);
            assert_eq!(out.nearest, Vec3::splat(f32::INFINITY));
            assert_eq!(out.inland, Vec2::ZERO);
            assert_eq!(out.is_sea, 0);
            assert_eq!(
                TryGetWildlifeCoast(std::ptr::null(), point, 5., &raw mut out),
                0
            );
            assert_eq!(out.nearest, Vec3::ZERO);
        }
    }
}

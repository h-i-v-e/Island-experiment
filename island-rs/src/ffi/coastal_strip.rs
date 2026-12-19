//! Additive coastal-section API. Existing terrain option layouts stay unchanged.
use super::{MotuFernOptions, MotuForestOptions, MotuOptions, MotuReedOptions, c_void};
use crate::caves::{CaveNetworkOptions, CaveOptions, CaveWalkOptions};
use crate::{CoastalStripOptions, HybridForestOptions};

/// Version of the optional flat, periodically repeating coastal terrain generator.
#[unsafe(no_mangle)]
pub extern "C" fn GetCoastalStripApiVersion() -> u32 {
    1
}

/// Baked coastal geometry revision, independent of the stable option layout.
#[unsafe(no_mangle)]
pub extern "C" fn GetCoastalStripAlgorithmRevision() -> u32 {
    20
}

/// Scalar layout guard, callable before the host passes the new option block.
#[unsafe(no_mangle)]
pub extern "C" fn GetCoastalStripOptionsSize() -> u32 {
    u32::try_from(size_of::<CoastalStripOptions>()).expect("coastal option ABI fits in u32")
}

/// Generates one independently processed square section of a periodic coast.
/// The seed and all settings except `section_index` must match neighboring sections.
/// Null option blocks use defaults. Errors use `GetLastCaveGenerationError` on this
/// thread; a successful handle is owned and must be released with `ReleaseMotu`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuWithCoastalStrip(
    seed: i32,
    options: *const MotuOptions,
    forest: *const MotuForestOptions,
    reeds: *const MotuReedOptions,
    ferns: *const MotuFernOptions,
    caves: *const CaveOptions,
    network: *const CaveNetworkOptions,
    walk: *const CaveWalkOptions,
    hybrid: *const HybridForestOptions,
    strip: *const CoastalStripOptions,
) -> *mut c_void {
    // SAFETY: every non-null block is readable for its documented C layout.
    let strip = unsafe { strip.as_ref().copied() }.unwrap_or_default();
    unsafe {
        super::caves::CreateMotuWithProgressV1(
            seed,
            options,
            forest,
            reeds,
            ferns,
            caves,
            network,
            walk,
            hybrid,
            &raw const strip,
            std::ptr::null(),
        )
    }
}

/// Generate the uninhabited polar coast without final waterways or vegetation.
/// Null option blocks use defaults. Release a successful result with `ReleaseMotu`.
///
/// # Safety
/// All non-null options must be readable for this call. A non-null progress
/// word must satisfy the atomic access contract of `CreateMotuWithProgressV1`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuPolarCoastalStripV1(
    seed: i32,
    options: *const MotuOptions,
    caves: *const CaveOptions,
    network: *const CaveNetworkOptions,
    walk: *const CaveWalkOptions,
    strip: *const CoastalStripOptions,
    progress: *const std::sync::atomic::AtomicU32,
) -> *mut c_void {
    // SAFETY: the caller keeps the optional blocks live for this synchronous call.
    let (options, caves, network, walk, strip, progress) = unsafe {
        (
            options
                .as_ref()
                .copied()
                .map(Into::into)
                .unwrap_or_default(),
            caves.as_ref().copied().unwrap_or_default(),
            network.as_ref().copied().unwrap_or_default(),
            walk.as_ref().copied().unwrap_or_default(),
            strip.as_ref().copied().unwrap_or_default(),
            progress.as_ref(),
        )
    };
    let result = crate::Island::generate_polar_coastal_strip(
        u64::from(seed.cast_unsigned()),
        options,
        strip,
        caves,
        network,
        walk,
        progress,
    );
    super::caves::generation_handle(seed, "CreateMotuPolarCoastalStripV1", result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::CStr, ptr};

    #[test]
    fn additive_coastal_api_has_a_stable_layout_and_reports_invalid_sections() {
        assert_eq!(GetCoastalStripApiVersion(), 1);
        assert_eq!(GetCoastalStripAlgorithmRevision(), 20);
        assert_eq!(GetCoastalStripOptionsSize(), 20);
        let invalid = CoastalStripOptions {
            section_count: 0,
            ..CoastalStripOptions::default()
        };
        // SAFETY: the strip block is live and all other blocks deliberately use defaults.
        let handle = unsafe {
            CreateMotuWithCoastalStrip(
                -42,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                &raw const invalid,
            )
        };
        assert!(handle.is_null());
        let error = super::super::caves::GetLastCaveGenerationError();
        assert!(!error.is_null());
        // SAFETY: the error remains valid until another generation call on this thread.
        let message = unsafe { CStr::from_ptr(error) }.to_str().unwrap();
        assert!(message.contains("-42"));
        assert!(message.to_ascii_lowercase().contains("section"));

        // SAFETY: as above, with neither a progress word nor custom cave options.
        let polar = unsafe {
            CreateMotuPolarCoastalStripV1(
                17,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                &raw const invalid,
                ptr::null(),
            )
        };
        assert!(polar.is_null());
        let error = super::super::caves::GetLastCaveGenerationError();
        assert!(!error.is_null());
        // SAFETY: this is the most recent generation call on this thread.
        let message = unsafe { CStr::from_ptr(error) }.to_str().unwrap();
        assert!(message.contains("seed 17:"));
        assert!(message.to_ascii_lowercase().contains("section"));
    }
}

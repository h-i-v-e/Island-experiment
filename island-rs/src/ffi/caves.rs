use super::{
    ExportMesh, GenerationMethod, ISLAND_WORLD_METRES, Island, MotuFernOptions, MotuForestOptions,
    MotuOptions, MotuReedOptions, Vec2, Vec3, c_void, export_mesh, island_ref, ptr,
};
use crate::caves::{CAVE_REVISION, CaveNetworkOptions, CaveOptions, CaveStats, CaveWalkOptions};
use std::{cell::RefCell, ffi::c_char};

thread_local! {
    static LAST_GENERATION_ERROR: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Borrowed UTF-8 error from the last cave-enabled generation on this thread.
/// Null after success; valid until the next generation call on the same thread.
#[unsafe(no_mangle)]
pub extern "C" fn GetLastCaveGenerationError() -> *const c_char {
    LAST_GENERATION_ERROR.with_borrow(|error| {
        if error.is_empty() {
            ptr::null()
        } else {
            error.as_ptr().cast()
        }
    })
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct CaveInfo {
    pub id: u64,
    pub entrance: Vec3,
    pub inward: Vec2,
    pub chamber: Vec3,
    pub minimum: Vec2,
    pub maximum: Vec2,
    pub chunk_count: u32,
}

#[unsafe(no_mangle)]
pub extern "C" fn CaveAlgorithmRevision() -> u32 {
    CAVE_REVISION
}

/// Additive generation ABI: existing callers continue to generate without caves.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuWithCaves(
    seed: i32,
    options: *const MotuOptions,
    forest: *const MotuForestOptions,
    reeds: *const MotuReedOptions,
    ferns: *const MotuFernOptions,
    caves: *const CaveOptions,
) -> *mut c_void {
    // SAFETY: forwards the original readable option blocks; a null network
    // block deliberately preserves the original single-passage behaviour.
    unsafe { CreateMotuWithCaveNetworks(seed, options, forest, reeds, ferns, caves, ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuWithCaveNetworks(
    seed: i32,
    options: *const MotuOptions,
    forest: *const MotuForestOptions,
    reeds: *const MotuReedOptions,
    ferns: *const MotuFernOptions,
    caves: *const CaveOptions,
    network: *const CaveNetworkOptions,
) -> *mut c_void {
    // SAFETY: the legacy network ABI supplies no random-walk settings.
    unsafe {
        CreateMotuWithCaveWalks(
            seed,
            options,
            forest,
            reeds,
            ferns,
            caves,
            network,
            ptr::null(),
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuWithCaveWalks(
    seed: i32,
    options: *const MotuOptions,
    forest: *const MotuForestOptions,
    reeds: *const MotuReedOptions,
    ferns: *const MotuFernOptions,
    caves: *const CaveOptions,
    network: *const CaveNetworkOptions,
    walk: *const CaveWalkOptions,
) -> *mut c_void {
    // SAFETY: forwards the legacy blocks without enabling the experiment.
    unsafe {
        CreateMotuWithHybridForest(
            seed,
            options,
            forest,
            reeds,
            ferns,
            caves,
            network,
            walk,
            ptr::null(),
        )
    }
}

/// Additive opt-in API; does not change any existing C option block layout.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuWithHybridForest(
    seed: i32,
    options: *const MotuOptions,
    forest: *const MotuForestOptions,
    reeds: *const MotuReedOptions,
    ferns: *const MotuFernOptions,
    caves: *const CaveOptions,
    network: *const CaveNetworkOptions,
    walk: *const CaveWalkOptions,
    hybrid: *const crate::forest::HybridForestOptions,
) -> *mut c_void {
    // SAFETY: forwards the unchanged optional C blocks without selecting a strip.
    unsafe {
        CreateMotuWithProgressV1(
            seed,
            options,
            forest,
            reeds,
            ferns,
            caves,
            network,
            walk,
            hybrid,
            ptr::null(),
            ptr::null(),
        )
    }
}

/// Generate an island (null strip) or coastal section, optionally reporting phase codes.
/// All option blocks are borrowed for this call. A non-null progress word must be
/// aligned, writable, initialized to zero and accessed atomically until return.
/// No pointer is retained. Errors and ownership match `CreateMotuWithHybridForest`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMotuWithProgressV1(
    seed: i32,
    options: *const MotuOptions,
    forest: *const MotuForestOptions,
    reeds: *const MotuReedOptions,
    ferns: *const MotuFernOptions,
    caves: *const CaveOptions,
    network: *const CaveNetworkOptions,
    walk: *const CaveWalkOptions,
    hybrid: *const crate::forest::HybridForestOptions,
    strip: *const crate::CoastalStripOptions,
    progress: *const std::sync::atomic::AtomicU32,
) -> *mut c_void {
    // SAFETY: optional blocks must be readable for their documented C sizes.
    let (options, forest, reeds, ferns, caves, network, walk) = unsafe {
        (
            options
                .as_ref()
                .copied()
                .map(Into::into)
                .unwrap_or_default(),
            forest.as_ref().copied().map(Into::into).unwrap_or_default(),
            reeds.as_ref().copied().map(Into::into).unwrap_or_default(),
            ferns.as_ref().copied().map(Into::into).unwrap_or_default(),
            caves.as_ref().copied().unwrap_or_default(),
            network.as_ref().copied().unwrap_or_default(),
            walk.as_ref().copied().unwrap_or_default(),
        )
    };
    let mut forest: crate::ForestOptions = forest;
    // SAFETY: an optional experimental block is readable for its repr(C) size.
    forest.hybrid = unsafe { hybrid.as_ref().copied() };
    let seed_bits = u64::from(seed.cast_unsigned());
    // SAFETY: both optional inputs are live for this synchronous call only.
    let strip = unsafe { strip.as_ref().copied() };
    let progress = unsafe { progress.as_ref() };
    let result = Island::generate_with_shape(
        seed_bits,
        options,
        strip,
        forest,
        reeds,
        ferns,
        caves,
        network,
        walk,
        GenerationMethod::Cpu,
        progress,
    );
    let entry = if strip.is_some() {
        "CreateMotuWithCoastalStrip"
    } else {
        "CreateMotuWithCaveWalks"
    };
    generation_handle(seed, entry, result)
}

pub(super) fn generation_handle(
    seed: i32,
    entry: &str,
    result: Result<Island, String>,
) -> *mut c_void {
    LAST_GENERATION_ERROR.with_borrow_mut(Vec::clear);
    result.map_or_else(
        |error| {
            let error = format!("island seed {seed}: {error}");
            eprintln!("{entry}: {error}");
            LAST_GENERATION_ERROR.with_borrow_mut(|message| {
                *message = error.into_bytes();
                message.push(0);
            });
            ptr::null_mut()
        },
        |island| Box::into_raw(Box::new(island)).cast(),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn GetCaveCount(handle: *const c_void) -> u32 {
    // SAFETY: caller supplies a live, exclusively accessed island handle.
    unsafe { island_ref(handle) }.map_or(0, |i| u32::try_from(i.caves().caves.len()).unwrap_or(0))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn GetCaveStats(handle: *const c_void, output: *mut CaveStats) -> u8 {
    // SAFETY: output points to a writable CaveStats, handle is a live island.
    let (Some(island), Some(output)) = (unsafe { island_ref(handle) }, unsafe { output.as_mut() })
    else {
        return 0;
    };
    *output = island.caves().stats;
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn GetCaveInfo(
    handle: *const c_void,
    index: u32,
    output: *mut CaveInfo,
) -> u8 {
    // SAFETY: output points to writable CaveInfo, handle is a live island.
    let (Some(island), Some(output)) = (unsafe { island_ref(handle) }, unsafe { output.as_mut() })
    else {
        return 0;
    };
    *output = CaveInfo::default();
    let Some(cave) = island.caves().caves.get(index as usize) else {
        return 0;
    };
    *output = CaveInfo {
        id: cave.id,
        entrance: cave.entrance,
        inward: cave.inward,
        chamber: cave.nodes.last().map_or(cave.entrance, |n| n.floor),
        minimum: cave.minimum,
        maximum: cave.maximum,
        chunk_count: u32::try_from(cave.chunks.len() + 1).unwrap_or(0),
    };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateCaveMesh(
    handle: *const c_void,
    index: u32,
    chunk: u32,
    output: *mut ExportMesh,
) -> u8 {
    // SAFETY: output points to an unused ExportMesh. Returned ownership must be
    // passed once to ReleaseMesh, like every other generated mesh export.
    let Some(output) = (unsafe { output.as_mut() }) else {
        return 0;
    };
    *output = ExportMesh::default();
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return 0;
    };
    let Some(cave) = island.caves().caves.get(index as usize) else {
        return 0;
    };
    let Some(mesh) = cave
        .chunks
        .get(chunk as usize)
        .or_else(|| (chunk as usize == cave.chunks.len()).then_some(&cave.entrance_collider))
    else {
        return 0;
    };
    let cave_attributes = mesh
        .vertices
        .iter()
        .map(|p| {
            if chunk as usize == cave.chunks.len() {
                Vec2::new(1.0, 2.0)
            } else {
                cave.surface_attributes(&island.caves().options, *p * ISLAND_WORLD_METRES)
            }
        })
        .collect();
    // The export owns this copy independently of the resident island snapshot.
    let material = island.surface_weights_for(mesh);
    let environment = island.environment_values_for(mesh);
    let mut owned = mesh.clone();
    // Cave exports use UV0 for ambient/exterior metadata. The Unity transfer
    // restores terrain UVs from positions and stores this pair in UV2.
    owned.uv = cave_attributes;
    *output = export_mesh(owned, material, environment);
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateCaveFloorStoneMesh(
    handle: *const c_void,
    index: u32,
    output: *mut ExportMesh,
) -> u8 {
    // SAFETY: output is writable and unused; handle is a live island. Release
    // the returned mesh once with ReleaseMesh, including successful empty exports.
    let Some(output) = (unsafe { output.as_mut() }) else {
        return 0;
    };
    *output = ExportMesh::default();
    let Some(island) = (unsafe { island_ref(handle) }) else {
        return 0;
    };
    let Some(cave) = island.caves().caves.get(index as usize) else {
        return 0;
    };
    let mut mesh = cave.floor_stones();
    mesh.uv = mesh
        .vertices
        .iter()
        .map(|p| {
            let ambient = cave
                .surface_attributes(&island.caves().options, *p * ISLAND_WORLD_METRES)
                .x;
            Vec2::new(ambient, 3.0) // Decorative stone: render only, always stone albedo.
        })
        .collect();
    let material = island.surface_weights_for(&mesh);
    let environment = island.environment_values_for(&mesh);
    *output = export_mesh(mesh, material, environment);
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn GetCaveBranchCount(handle: *const c_void, index: u32) -> u32 {
    // SAFETY: caller supplies a live island handle.
    unsafe { island_ref(handle) }
        .and_then(|i| i.caves().caves.get(index as usize))
        .map_or(0, |c| u32::try_from(c.branches.len()).unwrap_or(0))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn GetCaveBranchNodeCount(
    handle: *const c_void,
    index: u32,
    branch: u32,
) -> u32 {
    // SAFETY: caller supplies a live island handle.
    unsafe { island_ref(handle) }
        .and_then(|i| i.caves().caves.get(index as usize))
        .and_then(|c| c.branches.get(branch as usize))
        .map_or(0, |b| u32::try_from(b.nodes.len()).unwrap_or(0))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn GetCaveBranchNode(
    handle: *const c_void,
    index: u32,
    branch: u32,
    node: u32,
    output: *mut Vec3,
) -> u8 {
    // SAFETY: output is a writable Vec3; handle remains live for this call.
    let Some(output) = (unsafe { output.as_mut() }) else {
        return 0;
    };
    *output = Vec3::ZERO;
    let Some(node) = (unsafe { island_ref(handle) })
        .and_then(|i| i.caves().caves.get(index as usize))
        .and_then(|c| c.branches.get(branch as usize))
        .and_then(|b| b.nodes.get(node as usize))
    else {
        return 0;
    };
    *output = node.floor;
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    fn fail_generation(seed: i32) -> String {
        let walk = CaveWalkOptions {
            end_probability: 0.0,
            ..CaveWalkOptions::default()
        };
        // SAFETY: options are either readable for the call or null defaults;
        // the error pointer is copied on this thread before the next call.
        unsafe {
            let handle = CreateMotuWithCaveWalks(
                seed,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                &raw const walk,
            );
            assert!(handle.is_null());
            CStr::from_ptr(GetLastCaveGenerationError())
                .to_str()
                .unwrap()
                .to_owned()
        }
    }

    #[test]
    fn generation_error_preserves_native_reason_and_is_thread_local() {
        let original = fail_generation(17);
        assert!(original.contains("island seed 17: invalid cave walk settings"));
        std::thread::spawn(|| {
            assert!(GetLastCaveGenerationError().is_null());
            assert!(fail_generation(29).contains("island seed 29:"));
        })
        .join()
        .unwrap();
        // SAFETY: no intervening generation occurred on this thread.
        assert_eq!(
            unsafe { CStr::from_ptr(GetLastCaveGenerationError()) }
                .to_str()
                .unwrap(),
            original
        );
        assert!(fail_generation(31).contains("island seed 31:"));
    }
}

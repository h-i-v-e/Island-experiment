use super::{ExportMesh, ISLAND_WORLD_METRES, Vec2, Vec4, export_mesh};
use crate::terrain::desert::DesertField;

/// Generates one 2 km desert tile. Row 0 starts at the coastal back edge.
///
/// # Safety
///
/// `output` must be null or writable for one unused `ExportMesh`. A mesh
/// returned with status 1 is owned by the caller and released with `ReleaseMesh`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateDesertTerrainMesh(
    seed: i32,
    section_index: u32,
    section_count: u32,
    inland_row: i64,
    maximum_height_metres: f32,
    output: *mut ExportMesh,
) -> u8 {
    if output.is_null() {
        return 0;
    }
    // SAFETY: a non-null output is a writable location, which may be uninitialized.
    unsafe { output.write(ExportMesh::default()) };
    let Some(field) = desert_field(
        seed,
        section_index,
        section_count,
        inland_row,
        maximum_height_metres,
    ) else {
        return 0;
    };
    let mesh = field.mesh(inland_row);
    let count = mesh.vertices.len();
    // Atlas material red is soil deficit. Sand has zero soil richness.
    let material = vec![Vec4::X; count];
    let environment = vec![Vec2::ZERO; count];
    unsafe { output.write(export_mesh(mesh, material, environment)) };
    1
}

/// Samples the rendered desert terrain in metres at a normalized tile position.
/// Invalid arguments return NaN.
#[unsafe(no_mangle)]
pub extern "C" fn SampleDesertTerrainHeight(
    seed: i32,
    section_index: u32,
    section_count: u32,
    inland_row: i64,
    maximum_height_metres: f32,
    local_x: f32,
    local_y: f32,
) -> f32 {
    if !(0.0..=1.0).contains(&local_x) || !(0.0..=1.0).contains(&local_y) {
        return f32::NAN;
    }
    let Some(field) = desert_field(
        seed,
        section_index,
        section_count,
        inland_row,
        maximum_height_metres,
    ) else {
        return f32::NAN;
    };
    field.mesh_height_metres(inland_row, local_x, local_y)
}

fn desert_field(
    seed: i32,
    section_index: u32,
    section_count: u32,
    inland_row: i64,
    maximum_height_metres: f32,
) -> Option<DesertField> {
    let max_height = maximum_height_metres / ISLAND_WORLD_METRES;
    (section_index < section_count && inland_row >= 0 && max_height.is_finite() && max_height > 0.0)
        .then_some(DesertField::new(
            u64::from(seed.cast_unsigned()),
            section_index,
            section_count,
            max_height,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{mem::MaybeUninit, ptr, slice};

    #[test]
    fn desert_mesh_ffi_exports_zero_soil_and_owned_geometry() {
        let mut output = MaybeUninit::uninit();
        // SAFETY: output is writable and its returned handle is released below.
        let status =
            unsafe { CreateDesertTerrainMesh(-42, 7, 8, i64::MAX, 400.0, output.as_mut_ptr()) };
        assert_eq!(status, 1);
        // SAFETY: the export has initialized output and owns each member buffer.
        let mut output = unsafe { output.assume_init() };
        assert!(!output.handle.is_null());
        assert_eq!(output.vertices.length, 16_641);
        assert_eq!(output.normals.length, output.vertices.length);
        assert_eq!(output.uv.length, output.vertices.length);
        assert_eq!(output.material.length, output.vertices.length);
        assert_eq!(output.environment.length, output.vertices.length);
        let material =
            unsafe { slice::from_raw_parts(output.material.data, output.material.length as usize) };
        assert!(material.iter().all(|&value| value == Vec4::X));
        let environment = unsafe {
            slice::from_raw_parts(output.environment.data, output.environment.length as usize)
        };
        assert!(environment.iter().all(|&value| value == Vec2::ZERO));
        // SAFETY: the borrowed slices are no longer used.
        unsafe { super::super::ReleaseMesh(&raw mut output) };
        assert!(output.handle.is_null());
    }

    #[test]
    fn desert_mesh_ffi_rejects_invalid_inputs() {
        for (index, count, row, height) in [
            (0, 0, 0, 400.0),
            (8, 8, 0, 400.0),
            (0, 8, -1, 400.0),
            (0, 8, 0, 0.0),
            (0, 8, 0, f32::NAN),
        ] {
            let mut output = ExportMesh::default();
            // SAFETY: the export is writable and unused.
            let status =
                unsafe { CreateDesertTerrainMesh(42, index, count, row, height, &raw mut output) };
            assert_eq!(status, 0);
            assert!(output.handle.is_null());
            assert!(SampleDesertTerrainHeight(42, index, count, row, height, 0.0, 0.0).is_nan());
        }
        assert_eq!(
            unsafe { CreateDesertTerrainMesh(42, 0, 8, 0, 400.0, ptr::null_mut()) },
            0
        );
        for (x, y) in [(f32::NAN, 0.0), (0.0, -0.01), (1.01, 0.0)] {
            assert!(SampleDesertTerrainHeight(42, 0, 8, 0, 400.0, x, y).is_nan());
        }
    }

    #[test]
    fn desert_height_ffi_matches_the_exported_faces() {
        let row = i64::MAX;
        let grid = desert_field(-42, 7, 8, row, 400.0).unwrap().mesh(row);
        for (x, y, expected_triangle) in [
            (0.0, 0.0, 0),
            (0.25 / 128.0, 0.5 / 128.0, 0),
            (0.625 / 128.0, 0.75 / 128.0, 1),
            (1.0, 1.0, 32_767),
        ] {
            let indices = &grid.triangles[expected_triangle * 3..][..3];
            let (a, b, c) = (
                grid.vertices[indices[0] as usize],
                grid.vertices[indices[1] as usize],
                grid.vertices[indices[2] as usize],
            );
            let normal = (b - a).cross(c - a);
            let expected = (a.z - (normal.x * (x - a.x) + normal.y * (y - a.y)) / normal.z)
                * ISLAND_WORLD_METRES;
            let actual = SampleDesertTerrainHeight(-42, 7, 8, row, 400.0, x, y);
            assert!((expected - actual).abs() < 0.000_03);
        }
    }
}

//! Optional paired renderer cache. The caller key identifies the preparation
//! recipe, and the mesh fingerprint also binds it to the actual native LODs.
//! Meshes and maps must always be restored as one unit because UVs can differ
//! between two valid unwraps of the same input.
use std::{
    io::{self, Read, Write},
    path::Path,
};

use bincode::Options;
use sha2::{Digest, Sha256};

use super::{
    Format, Island, Mesh, bincode_options, invalid_data, open_payload, validate_mesh, write_atomic,
};
use crate::terrain::{
    SurfaceAtlas, SurfaceMaps,
    surface_atlas::{MAX_TEXTURE_DIMENSION, SurfaceAtlasCache},
};

pub(super) const MAGIC: [u8; 8] = *b"MOTUATL\0";
// Bump for any change in unwrapping, baking, UV conventions or map encoding.
pub(super) const VERSION: u16 = 1;
const MAX_MESH_BYTES: u64 = 2 * 1024 * 1024 * 1024;

impl Island {
    /// Save both already-completed renderer atlases without triggering a bake.
    ///
    /// # Errors
    /// Rejects missing or failed bakes, invalid atlas data and I/O failures.
    pub fn save_atlas_snapshot(&self, path: &Path, key: &[u8; 32]) -> io::Result<()> {
        let [first, second] = self.surface_atlases.completed().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "both completed surface atlases are required",
            )
        })?;
        write_atomic(path, Format::Atlas, |encoder| {
            encoder.write_all(key)?;
            encoder.write_all(&self.atlas_source_hash()?)?;
            write_atlas(encoder, 1, first)?;
            write_atlas(encoder, 2, second)
        })
    }

    /// Restore both LODs before the first atlas or atlas-grid request.
    ///
    /// # Errors
    /// Rejects an initialized cache, mismatched key or source geometry, malformed
    /// data and I/O failures. Both slots remain untouched on every failure.
    pub fn load_atlas_snapshot(&mut self, path: &Path, key: &[u8; 32]) -> io::Result<()> {
        if !self.surface_atlases.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "surface atlas cache already initialized",
            ));
        }
        let (_, mut decoder) = open_payload(path, Format::Atlas)?;
        let mut stored = [0; 32];
        decoder.read_exact(&mut stored)?;
        if &stored != key {
            return Err(invalid_data("surface atlas key mismatch"));
        }
        decoder.read_exact(&mut stored)?;
        if stored != self.atlas_source_hash()? {
            return Err(invalid_data("surface atlas source mismatch"));
        }
        let atlases = [read_atlas(&mut decoder, 1)?, read_atlas(&mut decoder, 2)?];
        if decoder.read(&mut [0])? != 0 || decoder.limit() == 0 {
            return Err(invalid_data("unexpected trailing surface atlas data"));
        }
        self.surface_atlases = SurfaceAtlasCache::from_atlases(atlases);
        Ok(())
    }

    fn atlas_source_hash(&self) -> io::Result<[u8; 32]> {
        let mut hash = Sha256::new();
        let mut stream = io::BufWriter::with_capacity(128 * 1024, &mut hash);
        let source = (
            self.seed,
            &self.coarser_lods,
            &self.caves,
            self.terrain.has_road_coverage(),
            self.terrain.vertex_count(),
            self.forest.placements(),
        );
        bincode_options()
            .serialize_into(&mut stream, &source)
            .map_err(invalid_data)?;
        stream.flush()?;
        drop(stream);
        Ok(hash.finalize().into())
    }
}

fn pixel_count(lod: usize, width: u32, height: u32) -> io::Result<usize> {
    let dimension = Island::surface_atlas_dimension(lod)
        .ok_or_else(|| invalid_data("unsupported atlas LOD"))?;
    if !(1..=MAX_TEXTURE_DIMENSION).contains(&height)
        || !(dimension..=MAX_TEXTURE_DIMENSION).contains(&width)
        || !width.is_multiple_of(dimension)
    {
        return Err(invalid_data("invalid atlas dimensions"));
    }
    Ok(width as usize * height as usize)
}

fn validate_atlas_mesh(mesh: &Mesh) -> io::Result<()> {
    validate_mesh(mesh, "surface atlas")?;
    if mesh.uv.len() != mesh.vertices.len()
        || mesh
            .uv
            .iter()
            .any(|uv| uv.min_element() < 0. || uv.max_element() > 1.)
        || mesh.vertices.is_empty() != mesh.triangles.is_empty()
    {
        return Err(invalid_data("invalid surface atlas UVs or topology"));
    }
    Ok(())
}

fn write_atlas(mut writer: &mut impl Write, lod: usize, atlas: &SurfaceAtlas) -> io::Result<()> {
    let maps = &atlas.maps;
    let pixels = pixel_count(lod, maps.width, maps.height)?;
    if maps.normal_rgb.len() != 3 * pixels || maps.occlusion.len() != pixels {
        return Err(invalid_data("invalid surface atlas map lengths"));
    }
    validate_atlas_mesh(&atlas.mesh)?;
    bincode_options()
        .serialize_into(&mut writer, &(lod, maps.width, maps.height, &atlas.mesh))
        .map_err(invalid_data)?;
    // Keep the large map buffers as contiguous I/O instead of scalar bincode sequences.
    writer.write_all(&maps.normal_rgb)?;
    writer.write_all(&maps.occlusion)
}

fn read_atlas(mut reader: &mut impl Read, lod: usize) -> io::Result<SurfaceAtlas> {
    let (stored_lod, width, height): (usize, u32, u32) = bincode_options()
        .deserialize_from(&mut reader)
        .map_err(invalid_data)?;
    if stored_lod != lod {
        return Err(invalid_data("surface atlas LOD mismatch"));
    }
    let pixels = pixel_count(lod, width, height)?;
    let mesh: Mesh = bincode_options()
        .with_limit(MAX_MESH_BYTES)
        .deserialize_from(&mut reader)
        .map_err(invalid_data)?;
    validate_atlas_mesh(&mesh)?;
    let mut normal_rgb = vec![0; pixels * 3];
    reader.read_exact(&mut normal_rgb)?;
    let mut occlusion = vec![0; pixels];
    reader.read_exact(&mut occlusion)?;
    Ok(SurfaceAtlas {
        mesh,
        maps: SurfaceMaps {
            width,
            height,
            normal_rgb,
            occlusion,
        },
    })
}

#[cfg(test)]
impl Island {
    pub(crate) fn atlas_snapshot_fixture() -> Self {
        let mut island = Self::shared_forest_fixture(crate::ForestOptions::default());
        let atlases = [1, 2].map(|lod| {
            let width = Self::surface_atlas_dimension(lod).unwrap();
            let height = 3;
            let pixels = (width * height) as usize;
            let mut mesh = island.coarser_lods[lod - 1].clone();
            for uv in &mut mesh.uv {
                *uv = crate::Vec2::ONE - *uv;
            }
            SurfaceAtlas {
                mesh,
                maps: SurfaceMaps {
                    width,
                    height,
                    normal_rgb: [127, lod as u8, 255].repeat(pixels),
                    occlusion: vec![lod as u8; pixels],
                },
            }
        });
        island.surface_atlases = SurfaceAtlasCache::from_atlases(atlases);
        island
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoundingBox, ForestOptions};
    use std::{fs, path::PathBuf};

    const KEY: [u8; 32] = [33; 32];

    fn path() -> PathBuf {
        super::super::temporary_path(&std::env::temp_dir().join("motu-atlas-snapshot"))
    }

    fn empty() -> Island {
        Island::shared_forest_fixture(ForestOptions::default())
    }

    #[test]
    fn both_uv_layouts_maps_and_clipped_grids_roundtrip_without_baking() {
        let path = path();
        let source = Island::atlas_snapshot_fixture();
        source.save_atlas_snapshot(&path, &KEY).unwrap();
        let mut loaded = empty();
        loaded.load_atlas_snapshot(&path, &KEY).unwrap();
        assert!(loaded.surface_atlases.completed().is_some());
        for lod in [1, 2] {
            let atlas = loaded.cached_surface_atlas(lod).unwrap();
            assert_eq!(atlas, source.cached_surface_atlas(lod).unwrap());
            assert_ne!(atlas.mesh.uv, loaded.lod(lod).unwrap().uv);
            assert_eq!(
                source
                    .terrain_atlas_mesh_grid(lod, BoundingBox::default(), 4, 0)
                    .unwrap(),
                loaded
                    .terrain_atlas_mesh_grid(lod, BoundingBox::default(), 4, 0)
                    .unwrap(),
            );
        }
        assert!(loaded.load_atlas_snapshot(&path, &KEY).is_err());
        assert_eq!(
            loaded.surface_atlases.completed(),
            source.surface_atlases.completed()
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn missing_bake_does_not_initialize_slots_or_replace_an_existing_file() {
        let path = path();
        let island = empty();
        fs::write(&path, b"existing").unwrap();
        assert!(island.save_atlas_snapshot(&path, &KEY).is_err());
        assert!(island.surface_atlases.is_empty());
        assert_eq!(fs::read(&path).unwrap(), b"existing");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn sidecar_checks_key_native_mesh_version_and_checksum() {
        let path = path();
        let source = Island::atlas_snapshot_fixture();
        source.save_atlas_snapshot(&path, &KEY).unwrap();
        let mut island = empty();
        assert!(island.load_atlas_snapshot(&path, &[0; 32]).is_err());
        island.coarser_lods[1].vertices[0].z += 0.1;
        assert!(
            island
                .load_atlas_snapshot(&path, &KEY)
                .unwrap_err()
                .to_string()
                .contains("source mismatch")
        );
        assert!(island.surface_atlases.is_empty());
        let mut resident = empty();
        let mut bytes = fs::read(&path).unwrap();
        for offset in [8, bytes.len() - 1] {
            bytes[offset] ^= 4;
            fs::write(&path, &bytes).unwrap();
            assert!(resident.load_atlas_snapshot(&path, &KEY).is_err());
            assert!(resident.surface_atlases.is_empty());
            bytes[offset] ^= 4;
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn truncated_second_map_and_trailing_bytes_never_install_the_first_lod() {
        let path = path();
        let source = Island::atlas_snapshot_fixture();
        source.save_atlas_snapshot(&path, &KEY).unwrap();
        let (_, mut decoder) = open_payload(&path, Format::Atlas).unwrap();
        let mut payload = Vec::new();
        decoder.read_to_end(&mut payload).unwrap();
        drop(decoder);
        let mut resident = empty();
        for length in [payload.len() - 1, payload.len() + 1] {
            payload.resize(length, 1);
            write_atomic(&path, Format::Atlas, |writer| writer.write_all(&payload)).unwrap();
            assert!(resident.load_atlas_snapshot(&path, &KEY).is_err());
            assert!(resident.surface_atlases.is_empty());
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn texture_limits_and_mesh_validation_cover_empty_and_multi_page_outputs() {
        assert_eq!(pixel_count(1, 2048, 1).unwrap(), 2048);
        assert_eq!(pixel_count(2, 2048, 4096).unwrap(), 2048 * 4096);
        for (width, height) in [(1024, 0), (0, 1024), (1025, 50), (8192, 8193), (9216, 32)] {
            assert!(pixel_count(2, width, height).is_err());
        }
        validate_atlas_mesh(&Mesh::default()).unwrap();
        let [mut mesh, _] = empty().coarser_lods;
        mesh.uv[0].x = 1.2;
        assert!(validate_atlas_mesh(&mesh).is_err());
        mesh.uv.clear();
        assert!(validate_atlas_mesh(&mesh).is_err());
    }
}

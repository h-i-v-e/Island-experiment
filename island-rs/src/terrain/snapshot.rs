#[cfg(feature = "surface-atlas")]
mod atlas;
mod prepared;

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

use bincode::Options;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    CoastalStripOptions, Decorations, GenerationMethod, Island, IslandOptions, Mesh, Terrain,
    TerrainEnvironmentField, TerrainMaterialField,
    forest_edge_shrubs::{self, ShrubSurface},
};
use crate::{
    ferns::FernMeshes,
    forest::{ForestGenerationStats, ForestMeshes, ForestOptions},
    reeds::ReedMeshes,
    rivers::{River, WaterfallFoot},
};

const SNAPSHOT_MAGIC: [u8; 8] = *b"MOTUSNP\0";
const SNAPSHOT_VERSION: u16 = 25;
const PRE_POLAR_SNAPSHOT_VERSION: u16 = 24;
const PREPARED_MAGIC: [u8; 8] = *b"MOTUPRP\0";
const PREPARED_VERSION: u16 = 1;
const PRE_WEATHERED_CAVES_VERSION: u16 = 23;
const PRE_ESTUARY_SNAPSHOT_VERSION: u16 = 22;
const PRE_DESERT_SNAPSHOT_VERSION: u16 = 21;
const PRE_SHRUB_SNAPSHOT_VERSION: u16 = 20;
const COMPRESSION_ZSTD: u8 = 1;
const HEADER_LENGTH: u64 = 8 + 2 + 1 + 1 + 8 + 32;
const MAXIMUM_COMPRESSED_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAXIMUM_DECOMPRESSED_BYTES: u64 = 32 * 1024 * 1024 * 1024;
const ZSTD_COMPRESSION_LEVEL: i32 = 3;

#[derive(Serialize)]
struct IslandSnapshotRef<'a> {
    caves: &'a crate::caves::CaveSet,
    seed: u64,
    options: IslandOptions,
    generation_method: GenerationMethod,
    terrain: &'a Terrain,
    material: &'a TerrainMaterialField,
    environment: &'a TerrainEnvironmentField,
    coarser_lods: &'a [Mesh; 2],
    rivers: &'a [River],
    distance_to_land: &'a [f32],
    submerged_river_carve: &'a [f32],
    river_mesh: &'a Mesh,
    river_rock_mesh: &'a Mesh,
    waterfall_feet: &'a [WaterfallFoot],
    reeds: &'a ReedMeshes,
    ferns: &'a FernMeshes,
    forest: &'a ForestMeshes,
    forest_stats: &'a ForestGenerationStats,
    forest_options: ForestOptions,
    decorations: &'a Decorations,
}

#[derive(Deserialize)]
struct IslandSnapshotOwned {
    caves: crate::caves::CaveSet,
    seed: u64,
    options: IslandOptions,
    generation_method: GenerationMethod,
    terrain: Terrain,
    material: TerrainMaterialField,
    environment: TerrainEnvironmentField,
    coarser_lods: [Mesh; 2],
    rivers: Vec<River>,
    distance_to_land: Vec<f32>,
    submerged_river_carve: Vec<f32>,
    river_mesh: Mesh,
    river_rock_mesh: Mesh,
    waterfall_feet: Vec<WaterfallFoot>,
    reeds: ReedMeshes,
    ferns: FernMeshes,
    forest: ForestMeshes,
    forest_stats: ForestGenerationStats,
    forest_options: ForestOptions,
    decorations: Decorations,
}

pub(super) fn is_snapshot(path: &Path) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let mut magic = [0_u8; SNAPSHOT_MAGIC.len()];
    file.read_exact(&mut magic)?;
    Ok(magic == SNAPSHOT_MAGIC)
}

pub(super) fn save(island: &Island, path: &Path) -> io::Result<()> {
    if island.harbour.is_some()
        || island.terrain.harbour_sampling_bounds.is_some()
        || island.breakwater.is_some()
        || island.terrain.road_sampling_bounds.is_some()
        || island.terrain.has_cart_tracks()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "saved island snapshots must precede harbour, town road and cart-track preparation",
        ));
    }
    save_atomic(island, path, None)
}

#[derive(Clone, Copy)]
struct Preparation<'a> {
    key: &'a [u8; 32],
    town: &'a [u8],
}

fn save_atomic(
    island: &Island,
    path: &Path,
    preparation: Option<Preparation<'_>>,
) -> io::Result<()> {
    validate_island(island)?;
    let version = if island.polar_coast {
        SNAPSHOT_VERSION
    } else {
        PRE_POLAR_SNAPSHOT_VERSION
    };
    let format = if preparation.is_some() {
        Format::Prepared
    } else {
        Format::Generated(version)
    };
    write_atomic(path, format, |encoder| {
        write_island(island, encoder, version, preparation)
    })
}

fn write_island(
    island: &Island,
    encoder: &mut PayloadWriter,
    version: u16,
    preparation: Option<Preparation<'_>>,
) -> io::Result<()> {
    let snapshot = IslandSnapshotRef {
        caves: &island.caves,
        seed: island.seed,
        options: island.options,
        generation_method: island.generation_method,
        terrain: &island.terrain,
        material: &island.material,
        environment: &island.environment,
        coarser_lods: &island.coarser_lods,
        rivers: &island.rivers,
        distance_to_land: &island.distance_to_land,
        submerged_river_carve: &island.submerged_river_carve,
        river_mesh: &island.river_mesh,
        river_rock_mesh: &island.river_rock_mesh,
        waterfall_feet: &island.waterfall_feet,
        reeds: &island.reeds,
        ferns: &island.ferns,
        forest: &island.forest,
        forest_stats: &island.forest_stats,
        forest_options: island.forest_options,
        decorations: island.decorations(),
    };
    if let Some(prepared) = &preparation {
        encoder.write_all(prepared.key)?;
        encoder.write_all(&version.to_le_bytes())?;
        encoder.write_all(&(prepared.town.len() as u64).to_le_bytes())?;
    }
    bincode_options()
        .serialize_into(&mut *encoder, &snapshot)
        .map_err(invalid_data)?;
    bincode_options()
        .serialize_into(&mut *encoder, &island.coastal_strip)
        .map_err(invalid_data)?;
    bincode_options()
        .serialize_into(&mut *encoder, &island.estuary_locks)
        .map_err(invalid_data)?;
    if version > PRE_POLAR_SNAPSHOT_VERSION {
        bincode_options()
            .serialize_into(&mut *encoder, &island.polar_coast)
            .map_err(invalid_data)?;
    }
    if let Some(prepared) = &preparation {
        prepared::write(island, &mut *encoder)?;
        encoder.write_all(prepared.town)?;
    }
    Ok(())
}

type PayloadWriter = io::BufWriter<zstd::stream::write::Encoder<'static, File>>;

fn write_atomic(
    path: &Path,
    format: Format,
    write_payload: impl FnOnce(&mut PayloadWriter) -> io::Result<()>,
) -> io::Result<()> {
    let temporary_path = temporary_path(path);
    let file = OpenOptions::new()
        .write(true)
        .read(true)
        .create_new(true)
        .open(&temporary_path)?;
    let result = save_to_temporary_file(file, format, write_payload)
        .and_then(|()| fs::rename(&temporary_path, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }
    result
}

fn save_to_temporary_file(
    mut file: File,
    format: Format,
    write_payload: impl FnOnce(&mut PayloadWriter) -> io::Result<()>,
) -> io::Result<()> {
    file.write_all(&[0_u8; HEADER_LENGTH as usize])?;
    // Batch bincode's small scalar writes before handing them to zstd.
    let encoder = zstd::stream::write::Encoder::new(file, ZSTD_COMPRESSION_LEVEL)?;
    let mut encoder = io::BufWriter::with_capacity(128 * 1024, encoder);
    write_payload(&mut encoder)?;
    file = encoder
        .into_inner()
        .map_err(io::IntoInnerError::into_error)?
        .finish()?;
    file.flush()?;

    let file_length = file.metadata()?.len();
    let payload_length = file_length
        .checked_sub(HEADER_LENGTH)
        .ok_or_else(|| invalid_data("snapshot payload length underflow"))?;
    if payload_length > MAXIMUM_COMPRESSED_BYTES {
        return Err(invalid_data(
            "compressed snapshot exceeds the supported size",
        ));
    }
    let checksum = checksum_payload(&mut file, payload_length)?;
    file.seek(SeekFrom::Start(0))?;
    write_header(&mut file, format, payload_length, checksum)?;
    file.flush()?;
    file.sync_all()
}

pub(super) fn load(path: &Path) -> io::Result<Island> {
    let (version, mut decoder) = open_payload(path, Format::Generated(SNAPSHOT_VERSION))?;
    read_island(&mut decoder, version)
}

fn open_payload(path: &Path, format: Format) -> io::Result<(u16, io::Take<impl Read>)> {
    let mut file = File::open(path)?;
    let (version, payload_length) = read_header(&mut file, format)?;
    let actual_length = file.metadata()?.len();
    if actual_length != HEADER_LENGTH + payload_length {
        return Err(invalid_data("snapshot length does not match its header"));
    }

    let expected_checksum = read_checksum(&mut file)?;
    let actual_checksum = checksum_payload(&mut file, payload_length)?;
    if expected_checksum != actual_checksum {
        return Err(invalid_data("snapshot checksum mismatch"));
    }

    file.seek(SeekFrom::Start(HEADER_LENGTH))?;
    let compressed = file.take(payload_length);
    let decoder = zstd::stream::read::Decoder::new(compressed)?;
    let reader = io::BufReader::with_capacity(128 * 1024, decoder);
    Ok((version, reader.take(MAXIMUM_DECOMPRESSED_BYTES + 1)))
}

fn read_island(mut decoder: &mut impl Read, version: u16) -> io::Result<Island> {
    let snapshot: IslandSnapshotOwned = bincode_options()
        .with_limit(MAXIMUM_DECOMPRESSED_BYTES)
        .deserialize_from(&mut decoder)
        .map_err(invalid_data)?;
    let coastal_strip = if version >= PRE_ESTUARY_SNAPSHOT_VERSION {
        bincode_options()
            .deserialize_from(&mut decoder)
            .map_err(invalid_data)?
    } else {
        None
    };
    let estuary_locks = if version >= PRE_WEATHERED_CAVES_VERSION {
        bincode_options()
            .with_limit(MAXIMUM_DECOMPRESSED_BYTES)
            .deserialize_from(&mut decoder)
            .map_err(invalid_data)?
    } else {
        Vec::new()
    };
    let polar_coast = version > PRE_POLAR_SNAPSHOT_VERSION
        && bincode_options()
            .deserialize_from(&mut decoder)
            .map_err(invalid_data)?;
    snapshot.into_island(version, coastal_strip, estuary_locks, polar_coast)
}

impl IslandSnapshotOwned {
    fn into_island(
        mut self,
        version: u16,
        coastal_strip: Option<CoastalStripOptions>,
        estuary_locks: Vec<[u32; 2]>,
        polar_coast: bool,
    ) -> io::Result<Island> {
        validate_mesh(&self.terrain.mesh, "terrain")?;
        if estuary_locks.len() > self.terrain.vertex_count()
            || !estuary_locks.is_sorted_by(|a, b| a < b)
            || estuary_locks
                .iter()
                .flatten()
                .any(|&value| !f32::from_bits(value).is_finite())
        {
            return Err(invalid_data("snapshot estuary locks are invalid"));
        }
        for (index, mesh) in self.coarser_lods.iter().enumerate() {
            validate_mesh(mesh, &format!("terrain LOD {}", index + 1))?;
        }
        validate_mesh(&self.river_mesh, "river")?;
        validate_mesh(&self.river_rock_mesh, "river rocks")?;
        let vertex_count = self.terrain.mesh.vertices.len();
        if self.material.values.len() != vertex_count
            || self.environment.values.len() != vertex_count
            || self.distance_to_land.len() != vertex_count
            || self.submerged_river_carve.len() != vertex_count
        {
            return Err(invalid_data(
                "snapshot terrain sidecar lengths do not match its vertex count",
            ));
        }
        if self
            .submerged_river_carve
            .iter()
            .any(|value| !value.is_finite() || !(0.0..=1.0).contains(value))
        {
            return Err(invalid_data(
                "snapshot submerged-river-carve coverage contains invalid data",
            ));
        }
        self.options.validate().map_err(invalid_data)?;
        if let Some(strip) = coastal_strip {
            strip.validate(self.options).map_err(invalid_data)?;
        } else if polar_coast {
            return Err(invalid_data("polar terrain requires a coastal section"));
        }
        self.forest_options.validate().map_err(invalid_data)?;

        self.caves.validate().map_err(invalid_data)?;
        if version == PRE_SHRUB_SNAPSHOT_VERSION {
            self.decorations.bushes = forest_edge_shrubs::scatter(
                self.seed,
                ShrubSurface {
                    terrain: &self.terrain,
                    water: &self.river_mesh,
                    forest: &self.forest,
                    caves: &self.caves,
                    boulders: &self.decorations.boulders,
                },
            );
        }
        Ok(Island {
            caves: self.caves,
            seed: self.seed,
            options: self.options,
            coastal_strip,
            polar_coast,
            generation_method: self.generation_method,
            terrain: self.terrain,
            material: self.material,
            environment: self.environment,
            coarser_lods: self.coarser_lods,
            estuary_locks,
            rivers: self.rivers,
            harbour: None,
            breakwater: None,
            distance_to_land: self.distance_to_land,
            submerged_river_carve: self.submerged_river_carve,
            river_mesh: self.river_mesh,
            river_rock_mesh: self.river_rock_mesh,
            waterfall_feet: self.waterfall_feet,
            reeds: self.reeds,
            ferns: self.ferns,
            forest: self.forest,
            forest_stats: self.forest_stats,
            forest_options: self.forest_options,
            decorations: OnceLock::from(self.decorations),
            river_banks: super::river_banks::RiverBankCache::default(),
            timber: super::timber::TimberCache::default(),
            #[cfg(feature = "surface-atlas")]
            surface_atlases: super::surface_atlas::SurfaceAtlasCache::default(),
        })
    }
}

fn validate_island(island: &Island) -> io::Result<()> {
    island.caves.validate().map_err(invalid_data)?;
    validate_mesh(&island.terrain.mesh, "terrain")?;
    for (index, mesh) in island.coarser_lods.iter().enumerate() {
        validate_mesh(mesh, &format!("terrain LOD {}", index + 1))?;
    }
    validate_mesh(&island.river_mesh, "river")?;
    validate_mesh(&island.river_rock_mesh, "river rocks")?;
    Ok(())
}

fn validate_mesh(mesh: &Mesh, label: &str) -> io::Result<()> {
    let vertex_count = mesh.vertices.len();
    if mesh.normals.len() != vertex_count || (!mesh.uv.is_empty() && mesh.uv.len() != vertex_count)
    {
        return Err(invalid_data(format!(
            "{label} mesh attribute lengths do not match its vertex count"
        )));
    }
    validate_geometry(mesh, label)
}

// A routing mesh intentionally retains only vertices and connectivity.
fn validate_geometry(mesh: &Mesh, label: &str) -> io::Result<()> {
    let vertex_count = mesh.vertices.len();
    if !mesh.triangles.len().is_multiple_of(3)
        || mesh
            .triangles
            .iter()
            .any(|&vertex| vertex as usize >= vertex_count)
    {
        return Err(invalid_data(format!("{label} mesh indices are invalid")));
    }
    if mesh.vertices.iter().any(|value| !value.is_finite())
        || mesh.normals.iter().any(|value| !value.is_finite())
        || mesh.uv.iter().any(|value| !value.is_finite())
    {
        return Err(invalid_data(format!(
            "{label} mesh contains non-finite data"
        )));
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Format {
    Generated(u16),
    Prepared,
    #[cfg(feature = "surface-atlas")]
    Atlas,
}

impl Format {
    fn header(self) -> ([u8; 8], u16) {
        match self {
            Self::Generated(version) => (SNAPSHOT_MAGIC, version),
            Self::Prepared => (PREPARED_MAGIC, PREPARED_VERSION),
            #[cfg(feature = "surface-atlas")]
            Self::Atlas => (atlas::MAGIC, atlas::VERSION),
        }
    }
}

fn read_header(file: &mut File, format: Format) -> io::Result<(u16, u64)> {
    let mut magic = [0_u8; 8];
    file.read_exact(&mut magic)?;
    if magic != format.header().0 {
        return Err(invalid_data("unexpected Motu snapshot format"));
    }
    let version = read_u16(file)?;
    let supported = match format {
        Format::Generated(_) => matches!(
            version,
            PRE_SHRUB_SNAPSHOT_VERSION
                | PRE_DESERT_SNAPSHOT_VERSION
                | PRE_ESTUARY_SNAPSHOT_VERSION
                | PRE_WEATHERED_CAVES_VERSION
                | PRE_POLAR_SNAPSHOT_VERSION
                | SNAPSHOT_VERSION
        ),
        Format::Prepared => version == PREPARED_VERSION,
        #[cfg(feature = "surface-atlas")]
        Format::Atlas => version == atlas::VERSION,
    };
    if !supported {
        return Err(invalid_data(format!(
            "unsupported island snapshot version {version}"
        )));
    }
    let mut format = [0_u8; 2];
    file.read_exact(&mut format)?;
    if format != [COMPRESSION_ZSTD, 0] {
        return Err(invalid_data("unsupported snapshot compression format"));
    }
    let payload_length = read_u64(file)?;
    if payload_length > MAXIMUM_COMPRESSED_BYTES {
        return Err(invalid_data(
            "compressed snapshot exceeds the supported size",
        ));
    }
    Ok((version, payload_length))
}

fn read_checksum(file: &mut File) -> io::Result<[u8; 32]> {
    file.seek(SeekFrom::Start(8 + 2 + 1 + 1 + 8))?;
    let mut checksum = [0_u8; 32];
    file.read_exact(&mut checksum)?;
    Ok(checksum)
}

fn write_header(
    file: &mut File,
    format: Format,
    payload_length: u64,
    checksum: [u8; 32],
) -> io::Result<()> {
    let (magic, version) = format.header();
    file.write_all(&magic)?;
    file.write_all(&version.to_le_bytes())?;
    file.write_all(&[COMPRESSION_ZSTD, 0])?;
    file.write_all(&payload_length.to_le_bytes())?;
    file.write_all(&checksum)
}

fn checksum_payload(file: &mut File, payload_length: u64) -> io::Result<[u8; 32]> {
    file.seek(SeekFrom::Start(HEADER_LENGTH))?;
    let mut source = file.take(payload_length);
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024].into_boxed_slice();
    loop {
        let count = source.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hasher.finalize().into())
}

fn bincode_options() -> impl Options {
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_little_endian()
        .reject_trailing_bytes()
}

fn read_u16(source: &mut impl Read) -> io::Result<u16> {
    let mut bytes = [0_u8; 2];
    source.read_exact(&mut bytes)?;
    Ok(u16::from_le_bytes(bytes))
}

fn read_u64(source: &mut impl Read) -> io::Result<u64> {
    let mut bytes = [0_u8; 8];
    source.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

fn temporary_path(destination: &Path) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let mut name = destination.as_os_str().to_owned();
    name.push(format!(".tmp-{}-{unique}", std::process::id()));
    PathBuf::from(name)
}

fn invalid_data(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polar_coast_has_no_river_or_vegetation_after_snapshot_roundtrips() {
        use crate::caves::{CaveNetworkOptions, CaveOptions, CaveWalkOptions};

        let island = Island::generate_polar_coastal_strip(
            73,
            IslandOptions {
                terrain_size: 16,
                ..IslandOptions::default()
            },
            CoastalStripOptions::default(),
            CaveOptions::default(),
            CaveNetworkOptions::default(),
            CaveWalkOptions::default(),
            None,
        )
        .unwrap();
        let generated = temporary_path(&std::env::temp_dir().join("motu-polar-generated"));
        let prepared = temporary_path(&std::env::temp_dir().join("motu-polar-prepared"));
        let key = [8; 32];
        save(&island, &generated).unwrap();
        island.save_prepared_snapshot(&prepared, &key, &[]).unwrap();
        let restored = load(&generated).unwrap();
        let (restored_prepared, town) = Island::load_prepared_snapshot(&prepared, &key).unwrap();
        fs::remove_file(generated).unwrap();
        fs::remove_file(prepared).unwrap();

        assert!(town.is_empty());
        assert_eq!(island, restored);
        assert_eq!(island, restored_prepared);
        for section in [&island, &restored, &restored_prepared] {
            assert!(section.is_polar_coast());
            assert!(section.rivers().is_empty());
            assert_eq!(section.river_mesh(), &Mesh::default());
            assert!(section.waterfall_feet().is_empty());
            assert_eq!(section.forest, ForestMeshes::default());
            assert_eq!(section.reeds, ReedMeshes::default());
            assert_eq!(section.ferns, FernMeshes::default());
            assert!(section.decorations().trees().is_empty());
            assert!(section.decorations().bushes().is_empty());
            assert!(section.foliage_map(16).iter().all(|&pixel| pixel == 0));
            assert!(section.forest_shadow_mask(16).is_none());
            for lod in 0..=2 {
                let mesh = section.lod(lod).unwrap();
                assert!(mesh.vertices.iter().any(|vertex| vertex.z > 0.0));
                assert!(mesh.vertices.iter().any(|vertex| vertex.z < 0.0));
                let weights = section.surface_weights_for(mesh);
                assert!(
                    weights
                        .iter()
                        .all(|weight| weight.y == 0.0 && weight.z == 0.0)
                );
                #[cfg(feature = "surface-atlas")]
                assert!(
                    section
                        .unity_surface_weights_for(mesh)
                        .iter()
                        .all(|weight| weight.y == 0.0 && weight.z == 0.0)
                );
            }
            assert!(!section.horizon_mesh().triangles.is_empty());
            assert!(
                section
                    .sea_mask(16, 16)
                    .unwrap()
                    .rgba()
                    .chunks_exact(4)
                    .all(|pixel| pixel[2] == 0)
            );
        }
    }

    #[test]
    fn legacy_snapshot_replaces_generic_bushes_using_its_saved_forest() {
        use crate::{ISLAND_WORLD_METRES, Vec3, forest::TreePlacement};

        let mut island = Island::shared_forest_fixture(ForestOptions::default());
        island.forest.placements = (0_u16..10)
            .map(|index| TreePlacement {
                seed_ordinal: u32::from(index),
                terrain_vertex: u32::from(index),
                anchor: Vec3::new(630. + 9. * f32::from(index), 650., 40.) / ISLAND_WORLD_METRES,
                yaw_radians: 0.,
                scale: 1.,
                prototype: 0,
            })
            .collect();
        let old_bush = Vec3::new(0.31, 0.36, 0.02);
        island.decorations.get_mut().unwrap().bushes = vec![old_bush];
        let path = temporary_path(&std::env::temp_dir().join("motu-shrub-snapshot"));
        save(&island, &path).unwrap();
        let current = load(&path).unwrap();
        assert_eq!(current.decorations().bushes(), &[old_bush]);
        {
            let mut file = OpenOptions::new().write(true).open(&path).unwrap();
            file.seek(SeekFrom::Start(SNAPSHOT_MAGIC.len() as u64))
                .unwrap();
            file.write_all(&PRE_SHRUB_SNAPSHOT_VERSION.to_le_bytes())
                .unwrap();
        }
        let upgraded = load(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(upgraded.terrain, current.terrain);
        assert_eq!(upgraded.forest, current.forest);
        assert!(!upgraded.decorations().bushes().is_empty());
        assert!(!upgraded.decorations().bushes().contains(&old_bush));
    }

    #[test]
    fn snapshot_roundtrip_retains_estuary_shoreline_locks() {
        let mut island = Island::shared_forest_fixture(ForestOptions::default());
        let shore = island.terrain.mesh.vertices[3];
        island
            .estuary_locks
            .push(shore.truncate().to_array().map(f32::to_bits));
        let path = temporary_path(&std::env::temp_dir().join("motu-estuary-snapshot"));
        save(&island, &path).unwrap();
        let restored = load(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(restored.estuary_locks, island.estuary_locks);
    }

    #[test]
    fn shared_forest_snapshot_roundtrip_retains_catalog_placements_and_collision_proxies() {
        for latitude_degrees in [0.0, 70.0] {
            let forest_options = ForestOptions {
                noise_threshold: 0.0,
                prototype_count: 2,
                hybrid: Some(crate::forest::HybridForestOptions {
                    latitude_degrees,
                    altitude_cooling: 0.0,
                    variants_per_species: 2,
                }),
                ..ForestOptions::default()
            };
            let island = Island::shared_forest_fixture(forest_options);
            assert!(
                !island.forest.placements.is_empty(),
                "fixture must contain live trees"
            );
            let path = temporary_path(&std::env::temp_dir().join("motu-shared-forest-snapshot"));
            save(&island, &path).unwrap();
            let restored = load(&path).unwrap();
            if latitude_degrees == 0.0 {
                assert_unsupported_catalog_is_rejected(&path, &island.forest);
            }
            fs::remove_file(&path).unwrap();
            assert_eq!(restored.forest_options, forest_options);
            assert_eq!(restored.forest, island.forest);
            assert_eq!(restored.forest_stats, island.forest_stats);
            assert_eq!(restored.reeds, island.reeds);
            assert_eq!(restored.ferns, island.ferns);
            let catalog = island.forest.hybrid.as_ref().unwrap();
            let restored_catalog = restored.forest.hybrid.as_ref().unwrap();
            assert!(std::sync::Arc::ptr_eq(
                &catalog.prototypes,
                &restored_catalog.prototypes
            ));
            assert_eq!(restored_catalog.prototypes.len(), 6);
            assert_eq!(restored.forest.placements, island.forest.placements);
            assert_eq!(
                restored.forest_shadow_mask(256),
                island.forest_shadow_mask(256),
                "the shared bake must derive identically from an existing snapshot"
            );
            if latitude_degrees > 60.0 {
                assert!(
                    restored
                        .forest
                        .placements
                        .iter()
                        .all(|tree| (2..4).contains(&tree.prototype))
                );
            } else {
                assert!(
                    restored
                        .forest
                        .placements
                        .iter()
                        .any(|tree| tree.prototype < 2)
                );
                assert!(
                    restored
                        .forest
                        .placements
                        .iter()
                        .any(|tree| tree.prototype >= 4)
                );
            }
            let colliders = island
                .forest
                .trunk_colliders()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            let restored_colliders = restored
                .forest
                .trunk_colliders()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert!(!colliders.is_empty());
            assert_eq!(restored_colliders, colliders);
            assert!(restored.forest.lod0_foliage.vertices.is_empty());
            assert_eq!(
                restored.forest.lod1_foliage.vertices.len(),
                colliders.len() * 5
            );
            println!(
                "shared forest snapshot: latitude {latitude_degrees}, {} placements, {} colliders, six shared prototypes",
                restored.forest.placements.len(),
                colliders.len()
            );
        }
    }

    impl Island {
        pub(crate) fn shared_forest_fixture(forest_options: ForestOptions) -> Self {
            let vertices = (0_u16..6)
                .flat_map(|y| {
                    (0_u16..6).map(move |x| {
                        crate::Vec3::new(0.3 + f32::from(x) * 0.02, 0.3 + f32::from(y) * 0.02, 0.02)
                    })
                })
                .collect::<Vec<_>>();
            let triangles = (0_u32..5)
                .flat_map(|y| {
                    (0_u32..5).flat_map(move |x| {
                        let row = y * 6 + x;
                        [row, row + 1, row + 6, row + 1, row + 7, row + 6]
                    })
                })
                .collect();
            let vertex_count = vertices.len();
            let terrain = Terrain::new(Mesh {
                normals: vec![crate::Vec3::Z; vertex_count],
                uv: vertices.iter().map(|vertex| vertex.truncate()).collect(),
                vertices,
                triangles,
            });
            let (forest, forest_stats) = crate::forest::generate_forest(
                2018,
                &terrain,
                crate::forest::ForestSurface {
                    river_bed: &vec![false; vertex_count],
                    stones: &[],
                    reeds: &[],
                    deposited_depths: &vec![0.001; vertex_count],
                    sea_proximity: &vec![0.0; vertex_count],
                },
                forest_options,
            )
            .unwrap();
            Self {
                caves: crate::caves::CaveSet::default(),
                seed: 2018,
                options: IslandOptions {
                    terrain_size: 16,
                    ..IslandOptions::default()
                },
                coastal_strip: None,
                polar_coast: false,
                generation_method: GenerationMethod::Cpu,
                material: TerrainMaterialField {
                    values: vec![crate::Vec4::ZERO; vertex_count],
                },
                environment: TerrainEnvironmentField {
                    values: vec![crate::Vec2::ZERO; vertex_count],
                },
                coarser_lods: [terrain.mesh().clone(), terrain.mesh().clone()],
                estuary_locks: Vec::new(),
                terrain,
                rivers: Vec::new(),
                harbour: None,
                breakwater: None,
                distance_to_land: vec![0.0; vertex_count],
                submerged_river_carve: vec![0.0; vertex_count],
                river_mesh: Mesh::default(),
                river_rock_mesh: Mesh::default(),
                waterfall_feet: Vec::new(),
                reeds: ReedMeshes::default(),
                ferns: FernMeshes::default(),
                forest,
                forest_stats,
                forest_options,
                decorations: OnceLock::from(Decorations::default()),
                river_banks: super::super::river_banks::RiverBankCache::default(),
                timber: super::super::timber::TimberCache::default(),
                #[cfg(feature = "surface-atlas")]
                surface_atlases: super::super::surface_atlas::SurfaceAtlasCache::default(),
            }
        }
    }

    fn assert_unsupported_catalog_is_rejected(path: &Path, forest: &ForestMeshes) {
        let snapshot = fs::read(path).unwrap();
        let mut payload = zstd::stream::decode_all(&snapshot[HEADER_LENGTH as usize..]).unwrap();
        let forest_bytes = bincode_options().serialize(forest).unwrap();
        let forest_start = payload
            .windows(forest_bytes.len())
            .position(|bytes| bytes == forest_bytes)
            .unwrap();
        // Hybrid metadata is the final forest field: version u32, variant count u8.
        let catalog_start = forest_start + forest_bytes.len() - 5;
        let catalog_version = crate::forest::hybrid::CATALOG_VERSION;
        assert_eq!(
            &payload[catalog_start..catalog_start + 4],
            catalog_version.to_le_bytes()
        );
        payload[catalog_start..catalog_start + 4]
            .copy_from_slice(&(catalog_version + 1).to_le_bytes());
        let compressed =
            zstd::stream::encode_all(payload.as_slice(), ZSTD_COMPRESSION_LEVEL).unwrap();
        let checksum: [u8; 32] = Sha256::digest(&compressed).into();
        let mut file = File::create(path).unwrap();
        write_header(
            &mut file,
            Format::Generated(PRE_POLAR_SNAPSHOT_VERSION),
            u64::try_from(compressed.len()).unwrap(),
            checksum,
        )
        .unwrap();
        file.write_all(&compressed).unwrap();
        drop(file);
        let error = load(path).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(
            error
                .to_string()
                .contains("unsupported forest catalog version")
        );
    }

    #[test]
    fn header_rejects_an_unknown_version() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&SNAPSHOT_MAGIC);
        bytes.extend_from_slice(&(SNAPSHOT_VERSION + 1).to_le_bytes());
        bytes.extend_from_slice(&[COMPRESSION_ZSTD, 0]);
        bytes.extend_from_slice(&0_u64.to_le_bytes());
        bytes.extend_from_slice(&[0_u8; 32]);

        let path = temporary_path(Path::new("motu-version-test"));
        fs::write(&path, bytes).expect("write invalid snapshot fixture");
        let error = load(&path).expect_err("unknown version must fail");
        fs::remove_file(path).expect("remove invalid snapshot fixture");
        assert!(error.to_string().contains("unsupported"));
    }
}

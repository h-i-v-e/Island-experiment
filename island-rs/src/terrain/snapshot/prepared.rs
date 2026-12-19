//! The checked payload starts with the preparation key, base snapshot version and
//! town byte count. The ordinary island data is followed by the prepared terrain
//! fields omitted by Terrain's standard serializer, then the opaque town bytes.
use std::collections::BTreeMap;

use super::{
    Format, Island, MAXIMUM_DECOMPRESSED_BYTES, Mesh, PRE_POLAR_SNAPSHOT_VERSION, Preparation,
    SNAPSHOT_VERSION, Terrain, bincode_options, invalid_data, open_payload, read_island, read_u16,
    read_u64, save_atomic, validate_geometry, validate_mesh,
};
use crate::{
    DecorationClearance, Vec2,
    piers::{BreakwaterPlan, HarbourPlan},
    terrain::{
        cart_track_install::InstalledCartTracks, road_grade::CorridorIndex,
        town_footpaths::FootpathPaint,
    },
};
use bincode::Options;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read, Write},
    path::Path,
};

impl Island {
    pub(crate) const MAX_TOWN_BYTES: usize = 256 * 1024 * 1024;

    /// Atomically persist the finished native island and its matching managed town.
    ///
    /// # Errors
    /// Returns an error for invalid geometry, oversized town data or I/O failure.
    pub fn save_prepared_snapshot(
        &self,
        path: &Path,
        key: &[u8; 32],
        town: &[u8],
    ) -> io::Result<()> {
        if town.len() > Self::MAX_TOWN_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "town data exceeds 256 MiB",
            ));
        }
        save_atomic(self, path, Some(Preparation { key, town }))
    }

    /// Load one verified preparation without replaying any settlement operations.
    ///
    /// # Errors
    /// Rejects other formats, mismatched keys, corrupt data and I/O failures.
    pub fn load_prepared_snapshot(path: &Path, key: &[u8; 32]) -> io::Result<(Self, Vec<u8>)> {
        let (_, mut decoder) = open_payload(path, Format::Prepared)?;
        let mut saved_key = [0; 32];
        decoder.read_exact(&mut saved_key)?;
        if &saved_key != key {
            return Err(invalid_data("prepared island key mismatch"));
        }
        let version = read_u16(&mut decoder)?;
        if !matches!(version, PRE_POLAR_SNAPSHOT_VERSION | SNAPSHOT_VERSION) {
            return Err(invalid_data("unsupported prepared island base version"));
        }
        let length = read_u64(&mut decoder)?;
        if length > Self::MAX_TOWN_BYTES as u64 {
            return Err(invalid_data("town data exceeds 256 MiB"));
        }
        let mut island = read_island(&mut decoder, version)?;
        let state: PreparedOwned = bincode_options()
            .with_limit(MAXIMUM_DECOMPRESSED_BYTES)
            .deserialize_from(&mut decoder)
            .map_err(invalid_data)?;
        state.install(&mut island)?;
        let mut town = vec![0; length as usize];
        decoder.read_exact(&mut town)?;
        if decoder.read(&mut [0])? != 0 || decoder.limit() == 0 {
            return Err(invalid_data("unexpected trailing prepared island data"));
        }
        Ok((island, town))
    }
}

#[derive(Serialize)]
struct PreparedRef<'a> {
    harbour: Option<HarbourPlan>,
    breakwater: Option<BreakwaterPlan>,
    road_bounds: Option<[Vec2; 2]>,
    harbour_bounds: Option<[Vec2; 2]>,
    roads: Option<&'a CorridorIndex>,
    footpaths: Option<&'a BTreeMap<usize, f32>>,
    routing_mesh: Option<&'a Mesh>,
    tracks: Option<&'a InstalledCartTracks>,
    disturbed_ground: &'a [f32],
    clearances: &'a [DecorationClearance],
}

#[derive(Deserialize)]
struct PreparedOwned {
    harbour: Option<HarbourPlan>,
    breakwater: Option<BreakwaterPlan>,
    road_bounds: Option<[Vec2; 2]>,
    harbour_bounds: Option<[Vec2; 2]>,
    roads: Option<CorridorIndex>,
    footpaths: Option<BTreeMap<usize, f32>>,
    routing_mesh: Option<Mesh>,
    tracks: Option<InstalledCartTracks>,
    disturbed_ground: Vec<f32>,
    clearances: Vec<DecorationClearance>,
}

pub(super) fn write(island: &Island, encoder: &mut impl Write) -> io::Result<()> {
    let terrain = &island.terrain;
    let state = PreparedRef {
        harbour: island.harbour,
        breakwater: island.breakwater,
        road_bounds: terrain.road_sampling_bounds,
        harbour_bounds: terrain.harbour_sampling_bounds,
        roads: terrain.road_coverage.as_ref(),
        footpaths: terrain.footpaths.as_ref().map(|paint| &paint.weights),
        routing_mesh: terrain.cart_track_routing_mesh.as_ref(),
        tracks: terrain.cart_tracks.as_ref(),
        disturbed_ground: &terrain.disturbed_ground,
        clearances: &island.timber.clearances,
    };
    bincode_options()
        .serialize_into(encoder, &state)
        .map_err(invalid_data)
}

impl PreparedOwned {
    fn install(self, island: &mut Island) -> io::Result<()> {
        let terrain = &mut island.terrain;
        self.validate(terrain)?;
        island.timber.clearances = self.clearances;
        island.harbour = self.harbour;
        island.breakwater = self.breakwater;
        terrain.road_sampling_bounds = self.road_bounds;
        terrain.harbour_sampling_bounds = self.harbour_bounds;
        terrain.road_coverage = self
            .roads
            .map(CorridorIndex::restore)
            .transpose()
            .map_err(invalid_data)?;
        terrain.footpaths = self.footpaths.and_then(|weights| {
            FootpathPaint::new(&terrain.mesh, &terrain.triangle_index, weights)
        });
        terrain.cart_track_routing_mesh = self.routing_mesh;
        terrain.cart_tracks = self.tracks;
        if let Some(tracks) = &mut terrain.cart_tracks {
            tracks.surface.rebuild_bins();
            validate_mesh(terrain.cart_track_detail_mesh(), "cart track detail")?;
            for area in terrain.cart_bridge_clearance() {
                area.validate().map_err(invalid_data)?;
            }
        }
        terrain.disturbed_ground = self.disturbed_ground;
        Ok(())
    }

    fn validate(&self, terrain: &Terrain) -> io::Result<()> {
        for clearance in &self.clearances {
            clearance.validate().map_err(invalid_data)?;
        }
        let count = terrain.vertex_count();
        let index = &terrain.triangle_index;
        if index.dimension == 0
            || index.dimension.checked_mul(index.dimension) != index.offsets.len().checked_sub(1)
            || index.offsets.first() != Some(&0)
            || index.offsets.last() != Some(&index.faces.len())
            || !index.offsets.is_sorted()
            || index
                .faces
                .iter()
                .any(|&face| face as usize >= terrain.triangle_count())
        {
            return Err(invalid_data("invalid prepared terrain index"));
        }
        if self.road_bounds.is_some() != self.roads.is_some()
            || [self.road_bounds, self.harbour_bounds]
                .into_iter()
                .flatten()
                .any(|[min, max]| !min.is_finite() || !max.is_finite() || !min.cmplt(max).all())
        {
            return Err(invalid_data("invalid prepared terrain bounds"));
        }
        if !self.disturbed_ground.is_empty() && self.disturbed_ground.len() != count
            || self
                .disturbed_ground
                .iter()
                .any(|v| !(0.0..=1.0).contains(v))
            || self
                .footpaths
                .iter()
                .flatten()
                .any(|(&id, weight)| id >= count || !(0.0..=1.0).contains(weight))
        {
            return Err(invalid_data("invalid prepared ground coverage"));
        }
        if let Some(mesh) = &self.routing_mesh {
            validate_geometry(mesh, "cart track routing")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        File, ForestOptions, HEADER_LENGTH, PathBuf, ZSTD_COMPRESSION_LEVEL, fs, load, save,
        temporary_path, write_header,
    };
    use super::*;
    use crate::{
        ISLAND_WORLD_METRES, TownStairFoot, Vec3,
        roads::{RoadNetwork, RoadStation, RoadStrip},
        terrain::cart_tracks::CartTrackExit,
    };
    use sha2::{Digest, Sha256};

    const KEY: [u8; 32] = [91; 32];
    const TOWN: &[u8] = b"\x00\xff\x00managed\x00town";

    fn fixture_path() -> PathBuf {
        temporary_path(&std::env::temp_dir().join("motu-prepared-snapshot"))
    }

    fn roundtrip(island: &Island) -> Island {
        let path = fixture_path();
        island.save_prepared_snapshot(&path, &KEY, TOWN).unwrap();
        assert!(load(&path).is_err());
        assert_eq!(
            save(island, &path).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        let (restored, town) = Island::load_prepared_snapshot(&path, &KEY).unwrap();
        fs::remove_file(path).unwrap();
        assert_eq!(town, TOWN);
        assert_eq!(island, &restored);
        assert_eq!(island.timber.clearances, restored.timber.clearances);
        restored
    }

    #[test]
    fn prepared_roads_footpaths_clearance_and_vegetation_roundtrip() {
        let mut island = Island::shared_forest_fixture(ForestOptions {
            noise_threshold: 0.,
            ..Default::default()
        });
        let tree = island.forest.placements()[0].anchor.truncate() * ISLAND_WORLD_METRES;
        let area = DecorationClearance {
            centre: tree.to_array(),
            half_extents: [4., 4.],
            yaw: 0.2,
        };
        assert!(
            island
                .clear_settlement_ground(&[area])
                .unwrap()
                .trees_removed
                > 0
        );
        let road = RoadNetwork {
            strips: vec![RoadStrip {
                source: 0,
                start: 0,
                end: 1,
                half_width: 2.,
                stations: [645., 675.]
                    .map(|x| RoadStation {
                        point: Vec2::new(x, 650.),
                        height: 39.,
                    })
                    .to_vec(),
            }],
            junctions: Vec::new(),
            shoulder: 2.,
        };
        island.apply_town_roads(&road).unwrap();
        let foot = TownStairFoot {
            position: [660., 656.],
            house: [660., 660.],
        };
        assert!(island.paint_town_footpaths(&[foot], &[]).unwrap() > 0);
        assert!(island.prepare_timber(8));
        let mut restored = roundtrip(&island);
        assert!(restored.timber.index.get().is_none());
        assert!(restored.prepare_timber(8));
        assert!(restored.apply_town_roads(&road).is_err());
        assert!(
            restored
                .terrain
                .road_coverage_at(Vec2::new(660., 650.) / ISLAND_WORLD_METRES)
                > 0.99
        );
        assert_eq!(
            restored.surface_weights_for(restored.terrain.mesh()),
            island.surface_weights_for(island.terrain.mesh())
        );
    }

    #[test]
    fn prepared_harbour_preserves_dredging_and_wave_shelter() {
        let mut island = Island::shallow_harbour_fixture();
        let pier = island
            .prepare_coastal_harbour(Vec2::splat(1000.), &[])
            .unwrap()
            .unwrap();
        assert!(island.harbour.is_some() && island.terrain.harbour_sampling_bounds.is_some());
        let restored = roundtrip(&island);
        let berth = pier.layout.berth.position.truncate() / ISLAND_WORLD_METRES;
        assert_eq!(
            island.terrain.sample_height_map(berth.x, berth.y).to_bits(),
            restored
                .terrain
                .sample_height_map(berth.x, berth.y)
                .to_bits()
        );
        assert_eq!(
            island.sea_mask(64, 64).unwrap().rgba(),
            restored.sea_mask(64, 64).unwrap().rgba()
        );
    }

    #[test]
    fn prepared_detached_breakwater_preserves_shelter() {
        let mut island = Island::shared_forest_fixture(ForestOptions::default());
        let bounds = [Vec2::new(600., 450.), Vec2::new(800., 770.)];
        let coast = |point: Vec2| Some(((point.y - 690.) * 0.14).max(-13.));
        let layout =
            crate::piers::find_coastal_pier(700., 0., bounds, &coast, &|_| true, Some).unwrap();
        let plan = BreakwaterPlan::fit(&layout, bounds, &coast).unwrap();
        island.breakwater = Some(plan);
        let restored = roundtrip(&island);
        let berth = layout.berth.position.truncate();
        assert!(restored.breakwater.unwrap().wave_shelter(berth).suppression > 0.9);
    }

    #[test]
    fn prepared_tracks_keep_runs_detail_and_coverage() {
        let mut island = Island::shared_forest_fixture(ForestOptions::default());
        let exits =
            [(0, 630., 1.), (1, 765., -1.)].map(|(settlement_index, x, dx)| CartTrackExit {
                settlement_index,
                position: [x, 680., 40.],
                direction: [dx, 0.],
                half_width: 2.,
                curb: false,
            });
        island
            .prepare_cart_tracks(&exits, &[], false, Some(0), &[None; 2], None)
            .unwrap();
        assert!(island.terrain.has_cart_tracks());
        let restored = roundtrip(&island);
        assert_eq!(
            island.terrain.cart_track_detail_mesh(),
            restored.terrain.cart_track_detail_mesh()
        );
        let runs = island.terrain.cart_track_runs();
        let saved_runs = restored.terrain.cart_track_runs();
        assert_eq!(runs.len(), saved_runs.len());
        for (run, saved) in runs.iter().zip(saved_runs) {
            assert_eq!(run.points, saved.points);
            assert_eq!(run.link_index, saved.link_index);
            assert_eq!(run.joins_track, saved.joins_track);
        }
        let mid = Vec3::from_array(runs[0].points[runs[0].points.len() / 2]).truncate();
        let wheel = (mid + Vec2::Y * 0.6) / ISLAND_WORLD_METRES;
        let coverage = island.terrain.cart_track_coverage(wheel);
        assert!(coverage > 0.);
        assert_eq!(
            coverage.to_bits(),
            restored.terrain.cart_track_coverage(wheel).to_bits()
        );
    }

    #[test]
    fn prepared_snapshot_rejects_wrong_format_key_version_length_and_checksum() {
        let island = Island::shared_forest_fixture(ForestOptions::default());
        let path = fixture_path();
        save(&island, &path).unwrap();
        assert!(Island::load_prepared_snapshot(&path, &KEY).is_err());
        island.save_prepared_snapshot(&path, &KEY, &[]).unwrap();
        let (_, town) = Island::load_prepared_snapshot(&path, &KEY).unwrap();
        assert!(town.is_empty());
        assert!(Island::load_prepared_snapshot(&path, &[0; 32]).is_err());
        let mut bytes = fs::read(&path).unwrap();
        for offset in [0, 8, 10, 12, 20, bytes.len() - 1] {
            bytes[offset] ^= 0x80;
            fs::write(&path, &bytes).unwrap();
            assert!(
                Island::load_prepared_snapshot(&path, &KEY).is_err(),
                "offset {offset}"
            );
            bytes[offset] ^= 0x80;
        }
        fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
        assert!(Island::load_prepared_snapshot(&path, &KEY).is_err());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn prepared_snapshot_rejects_oversized_or_inexact_town_length_with_valid_checksum() {
        let island = Island::shared_forest_fixture(ForestOptions::default());
        let path = fixture_path();
        island.save_prepared_snapshot(&path, &KEY, TOWN).unwrap();
        let bytes = fs::read(&path).unwrap();
        let mut data = zstd::stream::decode_all(&bytes[HEADER_LENGTH as usize..]).unwrap();
        for length in [Island::MAX_TOWN_BYTES + 1, TOWN.len() - 1, TOWN.len() + 1] {
            data[34..42].copy_from_slice(&(length as u64).to_le_bytes());
            let compressed =
                zstd::stream::encode_all(data.as_slice(), ZSTD_COMPRESSION_LEVEL).unwrap();
            let mut file = File::create(&path).unwrap();
            write_header(
                &mut file,
                Format::Prepared,
                compressed.len() as u64,
                Sha256::digest(&compressed).into(),
            )
            .unwrap();
            file.write_all(&compressed).unwrap();
            drop(file);
            let error = Island::load_prepared_snapshot(&path, &KEY).unwrap_err();
            if length > Island::MAX_TOWN_BYTES {
                assert!(error.to_string().contains("256 MiB"));
            }
        }
        fs::remove_file(path).unwrap();
    }
}

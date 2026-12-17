use std::sync::Arc;
#[cfg(feature = "surface-atlas")]
use std::sync::OnceLock;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{
    Island, Terrain,
    cart_track_signs::{CartTrackDeparture, cart_track_departures},
    cart_track_surface::CartTrackSurface,
    cart_tracks::{
        CartTrackBlocker, CartTrackExit, CartTrackPier, CartTrackPlan, CartTrackPlanner,
        CartTrackRun,
    },
    town::DecorationClearance,
};
use crate::{Mesh, Vec2};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct InstalledCartTracks {
    pub(super) surface: CartTrackSurface,
    #[serde(
        serialize_with = "write_track_runs",
        deserialize_with = "read_track_runs"
    )]
    runs: Arc<[CartTrackRun]>,
    bridge_clearance: Vec<DecorationClearance>,
    detail: Option<Mesh>,
    #[cfg(feature = "surface-atlas")]
    #[serde(skip)]
    atlas: [OnceLock<Option<Mesh>>; 2],
}

// The public JSON report omits joins_track. The binary cache keeps it.
fn write_track_runs<S: Serializer>(
    runs: &[CartTrackRun],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(runs.iter().map(|run| (run, run.joins_track)))
}

fn read_track_runs<'de, D: Deserializer<'de>>(decoder: D) -> Result<Arc<[CartTrackRun]>, D::Error> {
    let runs = Vec::<(CartTrackRun, bool)>::deserialize(decoder)?;
    Ok(runs
        .into_iter()
        .map(|(mut run, joined)| {
            run.joins_track = joined;
            run
        })
        .collect())
}

impl PartialEq for InstalledCartTracks {
    fn eq(&self, other: &Self) -> bool {
        self.surface == other.surface
    }
}

#[derive(Serialize)]
pub(crate) struct CartTrackReport {
    #[serde(flatten)]
    plan: CartTrackPlan,
    #[serde(serialize_with = "serialize_runs")]
    runs: Arc<[CartTrackRun]>,
    run_count: usize,
    portals: Vec<CartTrackExit>,
    departures: Vec<CartTrackDeparture>,
}

fn serialize_runs<S: Serializer>(runs: &[CartTrackRun], serializer: S) -> Result<S::Ok, S::Error> {
    runs.serialize(serializer)
}

impl Terrain {
    pub(crate) fn has_cart_tracks(&self) -> bool {
        self.cart_tracks.is_some()
    }

    pub(crate) fn cart_track_runs(&self) -> &[CartTrackRun] {
        self.cart_tracks.as_ref().map_or(&[], |tracks| &tracks.runs)
    }

    pub(super) fn cart_bridge_clearance(&self) -> &[DecorationClearance] {
        self.cart_tracks
            .as_ref()
            .map_or(&[], |tracks| &tracks.bridge_clearance)
    }

    pub(crate) fn cart_track_coverage(&self, xy: Vec2) -> f32 {
        self.cart_tracks
            .as_ref()
            .map_or(0., |tracks| tracks.surface.coverage_at(xy))
    }

    pub(super) fn cart_track_corridor_overlaps(&self, min: Vec2, max: Vec2) -> bool {
        self.cart_tracks
            .as_ref()
            .is_some_and(|tracks| tracks.surface.corridor_overlaps(min, max))
    }

    pub(super) fn cart_track_height(&self, xy: Vec2, height: f32) -> f32 {
        self.cart_tracks.as_ref().map_or(height, |tracks| {
            height - tracks.surface.rut_cut(self, xy, height)
        })
    }

    pub(super) fn cart_track_detail_mesh(&self) -> &Mesh {
        self.cart_tracks
            .as_ref()
            .and_then(|tracks| tracks.detail.as_ref())
            .unwrap_or(self.mesh())
    }

    #[cfg(feature = "surface-atlas")]
    pub(super) fn cart_track_atlas_mesh<'a>(&'a self, lod: usize, mesh: &'a Mesh) -> &'a Mesh {
        let Some(tracks) = &self.cart_tracks else {
            return mesh;
        };
        tracks.atlas[lod - 1]
            .get_or_init(|| match tracks.surface.refined_mesh(mesh) {
                Ok(result) => result.map(|(refined, _)| refined),
                Err(reason) => {
                    eprintln!("Cart-track render refinement at LOD {lod}: {reason}");
                    None
                }
            })
            .as_ref()
            .unwrap_or(mesh)
    }
}

impl Island {
    pub(crate) fn prepare_cart_tracks(
        &mut self,
        exits: &[CartTrackExit],
        blockers: &[CartTrackBlocker],
        connect_coastal_seams: bool,
        capital: Option<usize>,
        centres: &[Option<Vec2>],
        pier: Option<(CartTrackPier, &[usize])>,
    ) -> Result<CartTrackReport, String> {
        if self.terrain.has_cart_tracks() {
            return Err("cart tracks have already been prepared on this island".into());
        }
        let mut inputs = exits.to_vec();
        let mut approaches = Vec::new();
        let mut portal_sides = Vec::new();
        let mut planner = CartTrackPlanner::new(self, blockers);
        if let Some((pier, _)) = pier {
            planner.block_pier_ramp(pier);
        } else if let Some(harbour) = &self.harbour {
            planner.block_landing(&harbour.layout.land_clearance());
        }
        let next_settlement = exits
            .iter()
            .map(|exit| exit.settlement_index + 1)
            .max()
            .unwrap_or(0)
            .max(centres.len());
        if connect_coastal_seams {
            for (side, boundary) in self.coastal_track_portals().into_iter().enumerate() {
                let inward = if side == 0 { Vec2::X } else { Vec2::NEG_X };
                let Some(points) =
                    boundary.and_then(|point| planner.portal_approach(point, inward))
                else {
                    continue;
                };
                let Some(&position) = points.last() else {
                    continue;
                };
                inputs.push(CartTrackExit {
                    settlement_index: next_settlement + side,
                    position,
                    direction: inward.to_array(),
                    half_width: 0.9,
                    curb: false,
                });
                approaches.push(points);
                portal_sides.push(i32::from(side != 0));
            }
        }
        let portal_end = inputs.len();
        // The pier is a terminal only. It must not seed the settlement tree or
        // take a position in the published coastal portals.
        let pier_destinations = pier.and_then(|(pier, destinations)| {
            inputs.push(pier.exit(next_settlement + 2)?);
            Some(destinations)
        });
        let mut plan = if inputs.is_empty() {
            CartTrackPlan::default()
        } else {
            planner.plan(&inputs, capital, centres, exits.len(), pier_destinations)
        };
        extend_portal_approaches(&mut plan, exits.len(), &approaches);
        let surface = CartTrackSurface::new(&plan.runs, &plan.bridges);
        let departures = cart_track_departures(
            self,
            &planner,
            &plan,
            &surface,
            &inputs[..portal_end],
            &portal_sides,
        );
        let clearance = cart_track_clearance(&plan);
        let runs = Arc::from(std::mem::take(&mut plan.runs));
        if !surface.is_empty() {
            let detail = surface.rutted_mesh(&self.terrain)?;
            for batch in clearance.chunks(4096) {
                self.clear_settlement_ground(batch)?;
            }
            self.terrain.cart_tracks = Some(InstalledCartTracks {
                surface,
                bridge_clearance: plan.bridge_clearance().collect(),
                runs: Arc::clone(&runs),
                detail,
                #[cfg(feature = "surface-atlas")]
                atlas: Default::default(),
            });
            self.terrain.cart_track_routing_mesh = None;
        }
        Ok(CartTrackReport {
            run_count: runs.len(),
            runs,
            plan,
            portals: inputs.drain(exits.len()..portal_end).collect(),
            departures,
        })
    }
}

fn extend_portal_approaches(
    plan: &mut CartTrackPlan,
    first_portal: usize,
    approaches: &[Vec<[f32; 3]>],
) {
    let approach = |exit: usize| {
        exit.checked_sub(first_portal)
            .and_then(|i| approaches.get(i))
    };
    for (link_index, link) in plan.links.iter().enumerate() {
        let mut runs = plan
            .runs
            .iter_mut()
            .filter(|run| run.link_index == link_index);
        let Some(first) = runs.next() else { continue };
        if !link.from_track
            && let Some(points) = approach(link.from_exit)
        {
            first
                .points
                .splice(..0, points[..points.len() - 1].iter().copied());
        }
        if let Some(points) = approach(link.to_exit) {
            let last = runs.last().unwrap_or(first);
            last.points
                .extend(points[..points.len() - 1].iter().rev().copied());
        }
    }
}

fn cart_track_clearance(plan: &CartTrackPlan) -> Vec<DecorationClearance> {
    const POINTS_PER_SPAN: usize = 6;
    const TRACK_CLEARANCE_METRES: f32 = 1.05;
    let mut result = Vec::new();
    for run in &plan.runs {
        for begin in (0..run.points.len().saturating_sub(1)).step_by(POINTS_PER_SPAN) {
            let end = (begin + POINTS_PER_SPAN).min(run.points.len() - 1);
            let xy = |point: [f32; 3]| Vec2::new(point[0], point[1]);
            let origin = xy(run.points[begin]);
            let tangent = (xy(run.points[end]) - origin).normalize_or(Vec2::X);
            let normal = tangent.perp();
            let (mut min, mut max) = (Vec2::ZERO, Vec2::ZERO);
            for &point in &run.points[begin + 1..=end] {
                let offset = xy(point) - origin;
                let local = Vec2::new(tangent.dot(offset), normal.dot(offset));
                min = min.min(local);
                max = max.max(local);
            }
            let centre = (min + max) * 0.5;
            result.push(DecorationClearance {
                centre: (origin + tangent * centre.x + normal * centre.y).to_array(),
                half_extents: ((max - min) * 0.5 + TRACK_CLEARANCE_METRES).to_array(),
                yaw: tangent.to_angle(),
            });
        }
    }
    result.extend(plan.bridge_clearance());
    result
}

//! Typed, versioned building authoring recipes. Dimensions are metres, Z is up.
pub use crate::decoration_anchors::DecorationAnchor;
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 1;

pub(crate) const fn one_storey() -> u8 {
    1
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BuildingRecipe {
    pub schema_version: u32,
    pub name: String,
    pub seed: u64,
    pub width: f32,
    pub depth: f32,
    pub wall_height: f32,
    /// Occupied storeys, including the ground floor. Wall height is per storey.
    #[serde(default = "one_storey")]
    pub storeys: u8,
    #[serde(default)]
    pub staircase: crate::stairs::StaircaseRecipe,
    pub wall_thickness: f32,
    pub floor_thickness: f32,
    #[serde(default)]
    pub foundation: FoundationRecipe,
    #[serde(default)]
    pub walls: WallRecipe,
    /// A Gothic church uses a connected cruciform shell instead of rectangular storeys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub church: Option<crate::ChurchRecipe>,
    /// A closed, tapered harbour tower. Wall height sets its gallery deck level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lighthouse: Option<crate::LighthouseRecipe>,
    /// A classical south portico and stonework on a rectangular building.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palladian: Option<crate::PalladianRecipe>,
    /// Through-floor loading wells, heavy framing and alternating straight stairs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warehouse: Option<crate::WarehouseRecipe>,
    pub roof: RoofRecipe,
    #[serde(default)]
    pub opening_defaults: crate::openings::OpeningDefaults,
    /// None preserves the authored opening list; Some regenerates it on resize.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening_generation: Option<crate::openings::OpeningGeneration>,
    #[serde(default)]
    pub openings: Vec<OpeningRecipe>,
    pub partitions: Vec<PartitionRecipe>,
    /// Ground-floor rooms attached to the main rectangular body.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<crate::ExtensionRecipe>,
    /// Labelled mounting points expressed in building-local metres.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decoration_anchors: Vec<DecorationAnchor>,
    /// One wall-attached, unlit fireplace and its roof-penetrating chimney.
    #[serde(default)]
    pub chimney: Option<ChimneyRecipe>,
    pub materials: MaterialPalette,
    #[serde(default)]
    pub grub_filter: crate::GrubFilter,
    pub atlas_size: u32,
}

/// Terrain may touch floor level anywhere within the foundation footprint.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FoundationRecipe {
    pub outset: f32,
    pub burial_depth: f32,
    pub stairs: bool,
    pub stair_run: StairRun,
}
impl Default for FoundationRecipe {
    fn default() -> Self {
        Self {
            outset: 0.08,
            burial_depth: 0.15,
            stairs: true,
            stair_run: StairRun::Outward,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StairRun {
    #[default]
    Outward,
    AlongWall,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Facade {
    South,
    East,
    North,
    West,
}
impl Facade {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Facade::South => "south",
            Facade::East => "east",
            Facade::North => "north",
            Facade::West => "west",
        }
    }
    pub const ALL: [Self; 4] = [Self::South, Self::East, Self::North, Self::West];
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::South => 0,
            Self::East => 1,
            Self::North => 2,
            Self::West => 3,
        }
    }
    #[must_use]
    pub fn length(self, recipe: &BuildingRecipe) -> f32 {
        match self {
            Self::South | Self::North => recipe.width,
            Self::East | Self::West => recipe.depth,
        }
    }
    /// Outward surface normal.
    #[must_use]
    pub const fn normal(self) -> [f32; 3] {
        match self {
            Self::South => [0., -1., 0.],
            Self::East => [1., 0., 0.],
            Self::North => [0., 1., 0.],
            Self::West => [-1., 0., 0.],
        }
    }
    /// Local horizontal axis: looking at the wall from outside, this points right.
    #[must_use]
    pub const fn tangent(self) -> [f32; 3] {
        match self {
            Self::South => [1., 0., 0.],
            Self::East => [0., 1., 0.],
            Self::North => [-1., 0., 0.],
            Self::West => [0., -1., 0.],
        }
    }
    #[must_use]
    pub fn point(self, recipe: &BuildingRecipe, along: f32, height: f32, inward: f32) -> [f32; 3] {
        let n = self.normal();
        let t = self.tangent();
        let half = match self {
            Self::South | Self::North => recipe.depth * 0.5,
            Self::East | Self::West => recipe.width * 0.5,
        };
        [
            n[0] * (half - inward) + t[0] * along,
            n[1] * (half - inward) + t[1] * along,
            height,
        ]
    }
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKind {
    Door,
    Window,
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HingeSide {
    Left,
    Right,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DoorStyle {
    #[default]
    Plank,
    FrameAndPanel,
}

impl DoorStyle {
    #[allow(clippy::trivially_copy_pass_by_ref)] // Serde's skip predicate borrows the field.
    const fn is_plank(&self) -> bool {
        matches!(self, Self::Plank)
    }
}

#[cfg(test)]
mod door_style_tests {
    use super::*;

    #[test]
    fn legacy_openings_keep_plank_doors_and_panel_choices_round_trip() {
        let value = serde_json::to_value(BuildingRecipe::hut()).unwrap();
        assert!(
            value["openings"]
                .as_array()
                .unwrap()
                .iter()
                .all(|o| o.get("door_style").is_none())
        );
        let mut recipe: BuildingRecipe = serde_json::from_value(value).unwrap();
        assert_eq!(recipe.openings[0].door_style, DoorStyle::Plank);
        recipe.openings[0].door_style = DoorStyle::FrameAndPanel;
        let encoded = serde_json::to_value(&recipe).unwrap();
        assert_eq!(encoded["openings"][0]["door_style"], "frame_and_panel");
        assert_eq!(
            serde_json::from_value::<BuildingRecipe>(encoded).unwrap(),
            recipe
        );
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningRecipe {
    pub id: String,
    /// Zero is the ground floor; sill remains relative to this floor.
    #[serde(default)]
    pub storey: u8,
    pub facade: Facade,
    pub kind: OpeningKind,
    /// Centre offset along the facade's tangent, measured from its midpoint.
    pub offset: f32,
    pub width: f32,
    pub height: f32,
    pub sill: f32,
    /// Legacy openings retain their authored dimensions unless opted in.
    #[serde(default)]
    pub use_default_dimensions: bool,
    /// None follows the building-wide rectangular window pane layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_panes: Option<crate::WindowPanes>,
    pub hinge: HingeSide,
    pub swing_degrees: f32,
    #[serde(default, skip_serializing_if = "DoorStyle::is_plank")]
    pub door_style: DoorStyle,
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoofKind {
    Gable,
    Shed,
    Hip,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WallStyle {
    #[default]
    Plain,
    WattleAndDaub,
}

impl WallStyle {
    #[must_use]
    pub const fn default_colour(self) -> [f32; 3] {
        match self {
            Self::Plain => [0.62, 0.38, 0.22],
            Self::WattleAndDaub => [0.78, 0.72, 0.59],
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct WallRecipe {
    pub style: WallStyle,
    pub beam_width: f32,
    pub frame_projection: f32,
    pub bay_width: f32,
}

impl Default for WallRecipe {
    fn default() -> Self {
        Self {
            style: WallStyle::Plain,
            beam_width: 0.14,
            frame_projection: 0.025,
            bay_width: 1.5,
        }
    }
}
/// Surface covering, independently of the structural roof shape.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoofCovering {
    #[default]
    StandingSeam,
    Slate,
    Thatch,
}
impl RoofCovering {
    /// Maximum relief above the main roof shell, in metres.
    #[must_use]
    pub const fn detail_height(self) -> f32 {
        match self {
            Self::StandingSeam => 0.018,
            Self::Slate => 0.025,
            Self::Thatch => 0.22,
        }
    }
    #[must_use]
    pub const fn default_colour(self) -> [f32; 3] {
        match self {
            Self::StandingSeam => [0.23, 0.28, 0.29],
            Self::Slate => [0.11, 0.13, 0.16],
            Self::Thatch => [0.27, 0.205, 0.12],
        }
    }
}
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoofRecipe {
    pub kind: RoofKind,
    #[serde(default)]
    pub covering: RoofCovering,
    pub rise: f32,
    pub overhang: f32,
    pub thickness: f32,
    /// Set slate proud of white-painted timber fascia, verge and soffit boards.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub timber_edges: bool,
}
impl RoofRecipe {
    pub(crate) fn has_timber_edges(&self) -> bool {
        self.timber_edges && self.covering == RoofCovering::Slate
    }

    pub(crate) fn detail_height(&self) -> f32 {
        if self.has_timber_edges() {
            0.01
        } else {
            self.covering.detail_height()
        }
    }

    /// Covering depth grows upwards, preserving the structural underside.
    #[must_use]
    pub fn effective_thickness(&self) -> f32 {
        match self.covering {
            RoofCovering::Thatch => self.thickness.max(0.45),
            RoofCovering::StandingSeam | RoofCovering::Slate => self.thickness,
        }
    }
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PartitionAxis {
    X,
    Y,
}
/// A complete internal cross-wall. The doorway is always open in the initial release.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PartitionRecipe {
    pub id: String,
    #[serde(default)]
    pub storey: u8,
    pub axis: PartitionAxis,
    pub offset: f32,
    pub door_offset: f32,
    pub door_width: f32,
    pub door_height: f32,
    #[serde(default)]
    pub use_default_door_dimensions: bool,
}
/// Dimensions of one wall-attached fireplace and chimney, all in metres.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChimneyRecipe {
    pub facade: Facade,
    pub offset: f32,
    pub width: f32,
    pub depth: f32,
    pub firebox_width: f32,
    pub firebox_height: f32,
    pub firebox_depth: f32,
    /// Hearth projection beyond the front of the fireplace breast.
    pub hearth_depth: f32,
    pub hearth_height: f32,
    pub stack_width: f32,
    pub stack_depth: f32,
    /// Clearance above the highest roof point under the complete stack footprint.
    pub height_above_roof: f32,
}
impl ChimneyRecipe {
    pub(crate) const MANTEL_OVERHANG: f32 = 0.20;
    pub(crate) const STANDARD: Self = Self {
        facade: Facade::North,
        offset: 0.,
        width: 1.6,
        depth: 0.73,
        firebox_width: 1.0,
        firebox_height: 0.96,
        firebox_depth: 0.55,
        hearth_depth: 0.25,
        hearth_height: 0.12,
        stack_width: 0.65,
        stack_depth: 0.5,
        height_above_roof: 0.8,
    };
}

impl Default for ChimneyRecipe {
    fn default() -> Self {
        Self::STANDARD
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialPalette {
    pub wall: [f32; 3],
    pub roof: [f32; 3],
    pub floor: [f32; 3],
    #[serde(default = "default_chimney_colour")]
    pub foundation: [f32; 3],
    #[serde(default = "default_slab_colour")]
    pub stone_slab: [f32; 3],
    #[serde(default = "default_ceiling_colour")]
    pub ceiling: [f32; 3],
    pub interior: [f32; 3],
    pub trim: [f32; 3],
    pub door: [f32; 3],
    pub glass: [f32; 4],
    #[serde(default = "default_chimney_colour")]
    pub chimney: [f32; 3],
    #[serde(default = "default_timber_colour")]
    pub timber: [f32; 3],
    /// Optional material recipe paths, resolved relative to the building source file.
    #[serde(default)]
    pub wall_recipe: Option<String>,
    #[serde(default)]
    pub roof_recipe: Option<String>,
    #[serde(default)]
    pub door_recipe: Option<String>,
    #[serde(default)]
    pub chimney_recipe: Option<String>,
    #[serde(default)]
    pub timber_recipe: Option<String>,
    #[serde(default)]
    pub floor_recipe: Option<String>,
    #[serde(default)]
    pub foundation_recipe: Option<String>,
    #[serde(default)]
    pub stone_slab_recipe: Option<String>,
    #[serde(default)]
    pub ceiling_recipe: Option<String>,
}
impl Default for MaterialPalette {
    fn default() -> Self {
        Self {
            wall: [0.62, 0.38, 0.22],
            roof: [0.23, 0.28, 0.29],
            floor: [0.38, 0.27, 0.17],
            foundation: default_chimney_colour(),
            stone_slab: default_slab_colour(),
            ceiling: default_ceiling_colour(),
            interior: [0.76, 0.72, 0.61],
            trim: [0.82, 0.76, 0.61],
            door: [0.30, 0.20, 0.12],
            glass: [0.65, 0.82, 0.88, 0.16],
            chimney: default_chimney_colour(),
            timber: default_timber_colour(),
            wall_recipe: None,
            roof_recipe: None,
            door_recipe: None,
            chimney_recipe: None,
            timber_recipe: None,
            floor_recipe: None,
            foundation_recipe: None,
            stone_slab_recipe: None,
            ceiling_recipe: None,
        }
    }
}
const fn default_chimney_colour() -> [f32; 3] {
    [0.255, 0.25, 0.23]
}
const fn default_slab_colour() -> [f32; 3] {
    [0.24, 0.25, 0.245]
}
const fn default_timber_colour() -> [f32; 3] {
    [0.09, 0.045, 0.022]
}
const fn default_ceiling_colour() -> [f32; 3] {
    [0.38, 0.27, 0.17]
}

impl Default for BuildingRecipe {
    fn default() -> Self {
        Self::hut()
    }
}
impl BuildingRecipe {
    pub(crate) fn has_stone_corners(&self) -> bool {
        self.warehouse.is_some() || self.palladian.is_some_and(|style| style.brick_walls)
    }

    #[must_use]
    pub fn floor_height(&self, storey: u8) -> f32 {
        f32::from(storey) * (self.wall_height + self.floor_thickness)
    }

    #[must_use]
    pub fn eaves_height(&self) -> f32 {
        self.floor_height(self.storeys.saturating_sub(1)) + self.wall_height
    }

    /// Generate entrances and windows from the footprint and shared dimensions.
    /// Validation reports dimensions that cannot accommodate the requested sizes.
    #[must_use]
    pub fn procedural(width: f32, depth: f32) -> Self {
        Self {
            width,
            depth,
            opening_generation: Some(crate::openings::OpeningGeneration::default()),
            openings: Vec::new(),
            ..Self::hut()
        }
    }

    #[must_use]
    pub fn hut() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            name: "Coastal hut".into(),
            seed: 42,
            width: 6.,
            depth: 5.,
            wall_height: 2.8,
            storeys: 1,
            staircase: crate::stairs::StaircaseRecipe::default(),
            wall_thickness: 0.2,
            floor_thickness: 0.16,
            foundation: FoundationRecipe::default(),
            walls: WallRecipe::default(),
            church: None,
            lighthouse: None,
            palladian: None,
            warehouse: None,
            roof: RoofRecipe {
                covering: RoofCovering::StandingSeam,
                kind: RoofKind::Gable,
                rise: 1.4,
                overhang: 0.35,
                thickness: 0.12,
                timber_edges: false,
            },
            opening_defaults: crate::openings::OpeningDefaults::default(),
            opening_generation: None,
            openings: vec![
                OpeningRecipe {
                    storey: 0,
                    id: "entrance".into(),
                    facade: Facade::South,
                    kind: OpeningKind::Door,
                    offset: 0.,
                    width: 1.15,
                    height: 2.2,
                    sill: 0.,
                    use_default_dimensions: false,
                    window_panes: None,
                    hinge: HingeSide::Left,
                    swing_degrees: 105.,
                    door_style: DoorStyle::Plank,
                },
                OpeningRecipe {
                    storey: 0,
                    id: "window-east".into(),
                    facade: Facade::East,
                    kind: OpeningKind::Window,
                    offset: 0.,
                    width: 1.4,
                    height: 1.1,
                    sill: 0.95,
                    use_default_dimensions: false,
                    window_panes: None,
                    hinge: HingeSide::Left,
                    swing_degrees: 90.,
                    door_style: DoorStyle::Plank,
                },
                OpeningRecipe {
                    storey: 0,
                    id: "window-west".into(),
                    facade: Facade::West,
                    kind: OpeningKind::Window,
                    offset: 0.,
                    width: 1.4,
                    height: 1.1,
                    sill: 0.95,
                    use_default_dimensions: false,
                    window_panes: None,
                    hinge: HingeSide::Left,
                    swing_degrees: 90.,
                    door_style: DoorStyle::Plank,
                },
            ],
            partitions: Vec::new(),
            extensions: Vec::new(),
            decoration_anchors: Vec::new(),
            chimney: Some(ChimneyRecipe::default()),
            materials: MaterialPalette::default(),
            grub_filter: crate::GrubFilter::default(),
            atlas_size: 512,
        }
    }
    #[must_use]
    pub fn cottage() -> Self {
        let mut r = Self::hut();
        r.name = "Island cottage".into();
        r.width = 9.;
        r.depth = 7.;
        r.roof.rise = 2.;
        r.chimney.as_mut().expect("hut chimney").offset = -2.5;
        r.openings[1].offset = -1.5;
        r.openings[2].offset = 1.5;
        r.partitions.push(PartitionRecipe {
            storey: 0,
            id: "cross-wall".into(),
            axis: PartitionAxis::X,
            offset: 0.7,
            door_offset: 0.,
            door_width: 1.1,
            door_height: 2.2,
            use_default_door_dimensions: false,
        });
        r.openings.extend([
            OpeningRecipe {
                storey: 0,
                id: "front-window".into(),
                facade: Facade::South,
                kind: OpeningKind::Window,
                offset: 2.7,
                width: 1.3,
                height: 1.1,
                sill: 0.95,
                use_default_dimensions: false,
                window_panes: None,
                hinge: HingeSide::Left,
                swing_degrees: 90.,
                door_style: DoorStyle::Plank,
            },
            OpeningRecipe {
                storey: 0,
                id: "rear-window".into(),
                facade: Facade::North,
                kind: OpeningKind::Window,
                offset: 0.,
                width: 1.4,
                height: 1.1,
                sill: 0.95,
                use_default_dimensions: false,
                window_panes: None,
                hinge: HingeSide::Left,
                swing_degrees: 90.,
                door_style: DoorStyle::Plank,
            },
        ]);
        r
    }
    #[must_use]
    pub fn workshop() -> Self {
        let mut r = Self::hut();
        r.name = "Harbour workshop".into();
        r.width = 10.;
        r.depth = 7.;
        r.wall_height = 3.4;
        r.roof.kind = RoofKind::Shed;
        r.roof.rise = 1.2;
        r.materials.wall = [0.49, 0.54, 0.49];
        r.openings[0].width = 1.5;
        r.openings[0].height = 2.6;
        r
    }
}

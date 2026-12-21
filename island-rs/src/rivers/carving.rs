use super::{
    Adjacency, BinaryHeap, HashSet, MAXIMUM_GENTLE_RIVER_GRADE, Mesh, Ordering,
    RIVER_CHANNEL_DRAINAGE_FLOOR, RIVER_SURFACE_OFFSET, RiverChannelSettings, RiverCrossSection,
    RiverNode, RiverSedimentBudget, ShoreConstraints, SurfaceMaterial, VecDeque,
    WATERFALL_LANDING_LENGTH_MULTIPLIER, WATERFALL_REFERENCE_ISLAND_HEIGHT,
    WATERFALL_SITE_BYPASS_MAX_HOPS, WATERFALL_SITE_MINIMUM_BANK_SPAN_FRACTION,
    WATERFALL_SUPPORT_RUN, WATERFALL_TARGET_EDGE_LENGTH, WaterfallClearanceIndex, WaterfallPatch,
    WaterfallPlacement, expand_vertex_mask_through_river_to_banks,
};

#[derive(Clone, Copy, Debug)]
pub(super) struct WaterfallDrop {
    pub(super) segment: usize,
    original_segment: usize,
    pub(super) height: f32,
    pub(super) placed: bool,
}

pub(super) struct RiverTerrain<'a> {
    pub(super) mesh: &'a mut Mesh,
    pub(super) adjacency: &'a Adjacency,
    pub(super) material: &'a mut SurfaceMaterial,
    pub(super) bedrock_rates: &'a [f32],
    pub(super) control_areas: &'a [f32],
    pub(super) shore: Option<&'a ShoreConstraints<'a>>,
}

impl RiverTerrain<'_> {
    pub(super) fn lower_vertex_exactly(
        &mut self,
        vertex: usize,
        depth: f32,
        budget: &mut RiverSedimentBudget,
    ) {
        if depth <= 0.0 || self.material.is_pinned(self.mesh.vertices[vertex]) {
            return;
        }
        let depth = self.shore.map_or(depth, |shore| {
            let point = self.mesh.vertices[vertex];
            (point.z - shore.height(point, point.z - depth)).max(0.0)
        });
        let loose_removed = depth.min(self.material.depths()[vertex]);
        let bedrock_removed = depth - loose_removed;
        self.mesh.vertices[vertex].z -= depth;
        let loose_depth = &mut self.material.depths_mut()[vertex];
        *loose_depth = (*loose_depth - loose_removed).max(0.0);
        if *loose_depth < crate::terrain::LOOSE_DEPTH_EPSILON {
            *loose_depth = 0.0;
        }
        budget.record_erosion(loose_removed, bedrock_removed, self.control_areas[vertex]);
    }

    pub(super) fn carve_vertex(
        &mut self,
        vertex: usize,
        target: f32,
        drainage_floor: f32,
        budget: &mut RiverSedimentBudget,
    ) {
        if self.material.is_pinned(self.mesh.vertices[vertex]) {
            return;
        }
        let point = self.mesh.vertices[vertex];
        let target = self
            .shore
            .map_or(target, |shore| shore.height(point, target));
        let requested = (point.z - target).max(0.0);
        if requested == 0.0 {
            return;
        }
        let loose_removed = requested.min(self.material.depths()[vertex]);
        let bedrock_rate = self.bedrock_rates[vertex]
            .max(drainage_floor)
            .clamp(0.0, 1.0);
        let bedrock_removed = (requested - loose_removed) * bedrock_rate;
        self.mesh.vertices[vertex].z -= loose_removed + bedrock_removed;
        let loose_depth = &mut self.material.depths_mut()[vertex];
        *loose_depth = (*loose_depth - loose_removed).max(0.0);
        if *loose_depth < crate::terrain::LOOSE_DEPTH_EPSILON {
            *loose_depth = 0.0;
        }
        budget.record_erosion(loose_removed, bedrock_removed, self.control_areas[vertex]);
    }

    pub(super) fn deposit_vertex(
        &mut self,
        vertex: usize,
        requested_depth: f32,
        available_volume: &mut f64,
    ) -> f64 {
        let area = f64::from(self.control_areas[vertex].max(0.0));
        if requested_depth <= 0.0
            || area <= f64::EPSILON
            || *available_volume <= 0.0
            || self.material.is_pinned(self.mesh.vertices[vertex])
        {
            return 0.0;
        }
        let volume = (f64::from(requested_depth) * area).min(*available_volume);
        let depth = (volume / area) as f32;
        self.mesh.vertices[vertex].z += depth;
        self.material.depths_mut()[vertex] += depth;
        *available_volume -= volume;
        volume
    }
}

#[cfg(test)]
mod coastal_pin_tests {
    use super::*;
    use crate::Vec3;

    #[test]
    fn river_carving_and_delta_deposition_preserve_pins_and_sediment_budgets() {
        let mut mesh = Mesh {
            vertices: vec![
                Vec3::new(0.0, 0.375, -0.006_422_86),
                Vec3::new(1.0, 0.75, 0.02),
                Vec3::new(0.5, 0.5, 0.1),
            ],
            triangles: vec![0, 1, 2],
            ..Mesh::default()
        };
        let adjacency = mesh.adjacency();
        let mut material = SurfaceMaterial::coastal_for_test(mesh.vertices.len());
        material.depths_mut().fill(0.02);
        let positions_before = mesh.vertices.clone();
        let material_before = material.clone();
        let mut budget = RiverSedimentBudget {
            carried: 0.5,
            loose_eroded: 0.3,
            bedrock_eroded: 0.2,
            ..RiverSedimentBudget::default()
        };
        let budget_before = budget;
        let mut available_volume = 1.0;
        let mut terrain = RiverTerrain {
            mesh: &mut mesh,
            adjacency: &adjacency,
            material: &mut material,
            bedrock_rates: &[1.0; 3],
            control_areas: &[1.0; 3],
            shore: None,
        };
        for vertex in [0, 1] {
            terrain.lower_vertex_exactly(vertex, 0.01, &mut budget);
            terrain.carve_vertex(vertex, -0.1, 1.0, &mut budget);
            assert!(
                terrain
                    .deposit_vertex(vertex, 0.02, &mut available_volume)
                    .abs()
                    < f64::EPSILON
            );
        }
        assert_eq!(terrain.mesh.vertices, positions_before);
        assert_eq!(*terrain.material, material_before);
        assert_eq!(available_volume.to_bits(), 1.0_f64.to_bits());
        let volumes = |budget: RiverSedimentBudget| {
            [
                budget.carried,
                budget.loose_eroded,
                budget.bedrock_eroded,
                budget.deposited,
                budget.exported,
            ]
            .map(f64::to_bits)
        };
        assert_eq!(volumes(budget), volumes(budget_before));

        terrain.lower_vertex_exactly(2, 0.01, &mut budget);
        assert!((terrain.mesh.vertices[2].z - 0.09).abs() < f32::EPSILON);
        terrain.carve_vertex(2, -0.1, 1.0, &mut budget);
        assert!((terrain.mesh.vertices[2].z + 0.1).abs() < f32::EPSILON);
        assert!(terrain.deposit_vertex(2, 0.02, &mut available_volume) > 0.0);
        assert!((terrain.mesh.vertices[2].z + 0.08).abs() < f32::EPSILON);
        assert!((terrain.material.depths()[2] - 0.02).abs() < f32::EPSILON);
        assert!(budget.carried > budget_before.carried);
        assert!(available_volume < 1.0);
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct RiverChannelParameters {
    pub(super) depth_multiplier: f32,
}

#[derive(Debug)]
pub(super) struct RiverCarveScratch {
    pub(super) gradients: Vec<f32>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct RiverProfileEnvironment<'a> {
    pub(super) mesh: &'a Mesh,
    pub(super) adjacency: &'a Adjacency,
    pub(super) ocean: &'a [bool],
}

#[derive(Debug, Default)]
pub(super) struct RiverProfileScratch {
    pub(super) gradients: Vec<f32>,
    pub(super) waterfall_drops: Vec<WaterfallDrop>,
    pub(super) waterfall_patches: Vec<WaterfallPatch>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct WaterfallSiteEnvironment<'a> {
    pub(super) adjacency: &'a Adjacency,
    pub(super) coverage: &'a [u8],
    pub(super) ocean: &'a [bool],
    pub(super) perimeter: &'a [bool],
    pub(super) rejected: &'a HashSet<usize>,
}

impl RiverCarveScratch {
    pub(super) fn new(_vertex_count: usize) -> Self {
        Self {
            gradients: Vec::new(),
        }
    }
}

#[derive(Debug)]
pub(super) struct WaterfallRelocation<'a> {
    pub(super) clearance: &'a WaterfallClearanceIndex,
    pub(super) patches: &'a mut Vec<WaterfallPatch>,
    pub(super) site: Option<WaterfallSiteEnvironment<'a>>,
    pub(super) river: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct RiverCarveOptions<'a> {
    pub(super) form_deltas: bool,
    pub(super) waterfall_placement: WaterfallPlacement,
    pub(super) channel_settings: RiverChannelSettings,
    pub(super) rejected_waterfall_vertices: &'a HashSet<usize>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct RiverCarveParameters<'a> {
    pub(super) downstream_surface: f32,
    pub(super) terminal_ocean: bool,
    pub(super) max_height: f32,
    pub(super) max_flow: u32,
    pub(super) depth_multiplier: f32,
    pub(super) cross_sections: &'a [RiverCrossSection],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RiverMouthTransition {
    pub(super) waterfall_segment: Option<usize>,
    pub(super) river_mesh_end: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct RiverCarveResult {
    pub(super) budget: RiverSedimentBudget,
    pub(super) river_mesh_end: Option<usize>,
}

pub(super) fn shape_and_carve_river(
    terrain: &mut RiverTerrain<'_>,
    nodes: &mut [RiverNode],
    waterfalls: &mut [bool],
    scratch: &mut RiverCarveScratch,
    ocean: &[bool],
    carve_submerged_mouth: bool,
    parameters: RiverCarveParameters<'_>,
) -> RiverCarveResult {
    let ocean_entry = parameters
        .terminal_ocean
        .then(|| river_ocean_entry(nodes, ocean, parameters.cross_sections))
        .flatten();
    let mouth = ocean_entry.map(|ocean_entry| river_mouth_transition(ocean_entry, waterfalls));
    let mut budget = RiverSedimentBudget::default();
    level_confluence_reach(
        terrain,
        nodes,
        waterfalls,
        parameters.downstream_surface,
        &mut budget,
    );
    let bed_end = mouth.map_or_else(
        || nodes.len().checked_sub(1),
        |mouth| mouth.river_mesh_end.checked_sub(1),
    );
    if let Some(bed_end) = bed_end {
        carve_stepped_bed(
            terrain,
            nodes,
            waterfalls,
            bed_end,
            parameters,
            &mut scratch.gradients,
            &mut budget,
        );
    }
    if let Some(mouth) = mouth.filter(|_| carve_submerged_mouth) {
        carve_submerged_river_mouth(
            terrain,
            nodes,
            waterfalls,
            mouth,
            parameters.cross_sections,
            &mut budget,
        );
    }
    RiverCarveResult {
        budget,
        river_mesh_end: mouth
            .filter(|_| carve_submerged_mouth)
            .map(|mouth| mouth.river_mesh_end),
    }
}

pub(super) fn form_river_profile(
    environment: RiverProfileEnvironment<'_>,
    nodes: &mut [RiverNode],
    waterfalls: &mut [bool],
    waterfall_placement: WaterfallPlacement,
    parameters: RiverCarveParameters<'_>,
    gradient_scratch: &mut Vec<f32>,
) -> Option<usize> {
    let mut surface = parameters.downstream_surface;
    let mut water_surface = parameters.downstream_surface;
    for (index, node) in nodes.iter_mut().enumerate().rev() {
        let vertex = environment.mesh.vertices[node.vertex];
        node.position = vertex;
        surface = surface.max(vertex.z).max(0.0);
        let depth = river_depth(
            environment.mesh,
            environment.adjacency,
            *node,
            parameters,
            parameters.cross_sections.get(index).copied(),
        );
        water_surface = water_surface.max(surface - depth * 0.35);
        node.surface = water_surface;
    }

    let ocean_entry = parameters
        .terminal_ocean
        .then(|| river_ocean_entry(nodes, environment.ocean, parameters.cross_sections))
        .flatten();
    let profile_end = ocean_entry.map_or_else(
        || nodes.len().saturating_sub(1),
        |ocean_entry| ocean_entry.saturating_sub(1),
    );
    form_waterfall_profile(
        nodes,
        waterfalls,
        parameters.cross_sections,
        profile_end,
        gradient_scratch,
        waterfall_placement,
    );
    ocean_entry
}

pub(super) fn form_waterfall_profile(
    nodes: &mut [RiverNode],
    waterfalls: &mut [bool],
    cross_sections: &[RiverCrossSection],
    end: usize,
    gradient_scratch: &mut Vec<f32>,
    placement: WaterfallPlacement,
) {
    if placement == WaterfallPlacement::Enabled {
        form_stepped_profile(nodes, waterfalls, cross_sections, end, gradient_scratch);
    } else {
        waterfalls.fill(false);
    }
}

pub(super) fn river_depth(
    mesh: &Mesh,
    adjacency: &Adjacency,
    node: RiverNode,
    parameters: RiverCarveParameters<'_>,
    cross_section: Option<RiverCrossSection>,
) -> f32 {
    if let Some(section) = cross_section.filter(|section| section.required_depth > 0.0) {
        return section.required_depth;
    }
    unfitted_river_depth(
        mesh,
        adjacency,
        node,
        parameters.max_height,
        parameters.max_flow,
        parameters.depth_multiplier,
    )
}

pub(super) fn unfitted_river_depth(
    mesh: &Mesh,
    adjacency: &Adjacency,
    node: RiverNode,
    max_height: f32,
    max_flow: u32,
    depth_multiplier: f32,
) -> f32 {
    let vertex = mesh.vertices[node.vertex];
    let altitude = ((max_height - vertex.z) / max_height.max(f32::EPSILON)).clamp(0.0, 1.0);
    let normalized_flow = (node.flow as f32 / max_flow.max(1) as f32).sqrt();
    let unconstrained = altitude
        * altitude
        * vertex.z.max(0.0)
        * 0.24
        * (node.flow as f32).sqrt()
        * depth_multiplier;
    let edge_limited =
        local_edge_length(mesh, adjacency, node.vertex) * normalized_flow.mul_add(0.18, 0.18);
    unconstrained.min(edge_limited)
}

pub(super) fn carve_stepped_bed(
    terrain: &mut RiverTerrain<'_>,
    nodes: &[RiverNode],
    waterfalls: &[bool],
    end: usize,
    parameters: RiverCarveParameters<'_>,
    bed_targets: &mut Vec<f32>,
    budget: &mut RiverSedimentBudget,
) {
    let end = end.min(nodes.len().saturating_sub(1));
    bed_targets.clear();
    bed_targets.extend(nodes[..=end].iter().enumerate().map(|(index, &node)| {
        node.surface
            - river_depth(
                terrain.mesh,
                terrain.adjacency,
                node,
                parameters,
                parameters.cross_sections.get(index).copied(),
            )
    }));

    let mut reach_start = 0;
    for segment in 0..end {
        if waterfalls[segment] {
            carve_bed_reach(
                terrain,
                &nodes[reach_start..=segment],
                &bed_targets[reach_start..=segment],
                budget,
            );
            reach_start = segment + 1;
        }
    }
    carve_bed_reach(
        terrain,
        &nodes[reach_start..=end],
        &bed_targets[reach_start..=end],
        budget,
    );
}

pub(super) fn carve_bed_reach(
    terrain: &mut RiverTerrain<'_>,
    nodes: &[RiverNode],
    targets: &[f32],
    budget: &mut RiverSedimentBudget,
) {
    for (node, &target) in nodes.iter().zip(targets) {
        terrain.carve_vertex(node.vertex, target, RIVER_CHANNEL_DRAINAGE_FLOOR, budget);
    }
}

fn waterfall_reach_length(half_width: f32) -> f32 {
    WATERFALL_SUPPORT_RUN + half_width * (1.0 + WATERFALL_LANDING_LENGTH_MULTIPLIER)
}

pub(super) fn form_stepped_profile(
    nodes: &mut [RiverNode],
    waterfalls: &mut [bool],
    cross_sections: &[RiverCrossSection],
    end: usize,
    gradient_scratch: &mut Vec<f32>,
) {
    waterfalls.fill(false);
    let end = end.min(nodes.len().saturating_sub(1));
    if end == 0 {
        return;
    }

    gradient_scratch.clear();
    gradient_scratch.reserve(end);
    for segment in 0..end {
        let start = segment.saturating_sub(2);
        let finish = (segment + 2).min(end - 1);
        let mut weighted_gradient = 0.0_f32;
        let mut total_weight = 0.0_f32;
        for neighbour in start..=finish {
            let distance = (nodes[neighbour].position.truncate()
                - nodes[neighbour + 1].position.truncate())
            .length()
            .max(f32::EPSILON);
            let drop = (nodes[neighbour].surface - nodes[neighbour + 1].surface).max(0.0);
            let separation = segment.abs_diff(neighbour) as f32;
            let weight = 3.0 - separation;
            weighted_gradient += drop / distance * weight;
            total_weight += weight;
        }
        gradient_scratch.push(weighted_gradient / total_weight.max(1.0));
    }

    let minimum_fall = WATERFALL_REFERENCE_ISLAND_HEIGHT * 0.0075;
    let maximum_fall = WATERFALL_REFERENCE_ISLAND_HEIGHT * 0.018;
    let gentle_reach_length = WATERFALL_REFERENCE_ISLAND_HEIGHT * 0.006;
    let steep_gradient = WATERFALL_REFERENCE_ISLAND_HEIGHT * 2.25;
    let mut terrace_end = end;
    let mut level = nodes[end].surface;
    let mut reach_length = 0.0_f32;
    let mut reach_half_width = 0.0_f32;
    for index in (1..end).rev() {
        reach_length += horizontal_distance(nodes[index], nodes[index + 1]);
        reach_half_width = reach_half_width.max(
            cross_sections
                .get(index)
                .map_or(0.0, |section| section.target_half_width),
        );
        let gradient_response = (gradient_scratch[index] / steep_gradient)
            .clamp(0.0, 1.0)
            .sqrt();
        let target_fall = (maximum_fall - minimum_fall).mul_add(gradient_response, minimum_fall);
        let profile_reach_length = gentle_reach_length * (1.0 - gradient_response * 0.9);
        let support_length = waterfall_reach_length(reach_half_width);
        let available_rise = nodes[index].surface - level;
        if reach_length < profile_reach_length.max(support_length) || available_rise < target_fall {
            continue;
        }
        // Retain legacy adaptive fall selection, but consume the full natural
        // rise instead of accumulating capped increments from the outlet.
        // Unfinished source/shore approaches remain on their original grade.
        for node in &mut nodes[index + 1..terrace_end] {
            node.surface = level;
        }
        waterfalls[index] = true;
        level = nodes[index].surface;
        terrace_end = index;
        reach_length = 0.0;
        reach_half_width = 0.0;
    }
}

/// Shifts the reach containing `anchor` down by its junction correction while
/// preserving its slope. Lower downstream nodes only until the existing grade
/// falls below the new junction level.
///
/// Returns whether the correction reached the river's terminal node.
pub(super) fn lower_profile_reach_through_confluence(
    nodes: &mut [RiverNode],
    waterfalls: &mut [bool],
    anchor: usize,
    target_surface: f32,
) -> bool {
    let Some(anchor_surface) = nodes.get(anchor).map(|node| node.surface) else {
        return false;
    };
    if !target_surface.is_finite() {
        return false;
    }
    let target_surface = target_surface.min(anchor_surface);

    let reach_start = waterfalls[..anchor.min(waterfalls.len())]
        .iter()
        .rposition(|&waterfall| waterfall)
        .map_or(0, |waterfall| waterfall + 1);
    let mut reach_end = anchor;
    while nodes
        .get(reach_end + 1)
        .is_some_and(|node| node.surface > target_surface + f32::EPSILON)
    {
        reach_end += 1;
    }
    if reach_end == anchor && anchor_surface <= target_surface + f32::EPSILON {
        return false;
    }

    let correction = anchor_surface - target_surface;
    for node in &mut nodes[reach_start..=anchor] {
        node.surface -= correction;
    }
    for node in &mut nodes[anchor + 1..=reach_end] {
        node.surface = node.surface.min(target_surface);
    }

    let affected_segment_start = reach_start.saturating_sub(1);
    let affected_segment_end = (reach_end + 1)
        .min(nodes.len().saturating_sub(1))
        .min(waterfalls.len());
    for segment in affected_segment_start..affected_segment_end {
        if waterfalls[segment]
            && nodes[segment].surface <= nodes[segment + 1].surface + f32::EPSILON
        {
            waterfalls[segment] = false;
        }
    }

    reach_end + 1 == nodes.len()
}

pub(super) fn enforce_gentle_river_profile(
    mesh: &Mesh,
    nodes: &[RiverNode],
    waterfalls: &[bool],
    sections: &mut [RiverCrossSection],
) -> usize {
    let segment_count = nodes
        .len()
        .saturating_sub(1)
        .min(waterfalls.len())
        .min(sections.len().saturating_sub(1));
    let mut adjusted = 0;
    for segment in 0..segment_count {
        let distance = mesh.vertices[nodes[segment].vertex]
            .truncate()
            .distance(mesh.vertices[nodes[segment + 1].vertex].truncate())
            .max(f32::EPSILON);
        let maximum_gentle_drop = distance * MAXIMUM_GENTLE_RIVER_GRADE;
        let surface_drop = (nodes[segment].surface - nodes[segment + 1].surface).max(0.0);
        if surface_drop > maximum_gentle_drop + f32::EPSILON {
            // Waterfall selection belongs to `form_stepped_profile`, before
            // conflict relocation and terrace construction. Turning an
            // already-carved slope into a waterfall here creates a curtain
            // without a matching upper terrace or lower landing.
            continue;
        }
        if waterfalls[segment] {
            continue;
        }

        let maximum_downstream_depth = (sections[segment].required_depth + maximum_gentle_drop
            - surface_drop)
            .max(RIVER_SURFACE_OFFSET);
        if sections[segment + 1].required_depth > maximum_downstream_depth {
            sections[segment + 1].required_depth = maximum_downstream_depth;
            adjusted += 1;
        }
    }
    adjusted
}

/// Makes the incoming flat reach meet the joined river without a raised lip.
/// The nearest upstream waterfall absorbs the correction as additional fall,
/// leaving every earlier terrace unchanged. The later bed and bank passes use
/// these shifted surfaces, so the same correction is carved into the terrain.
pub(super) fn level_confluence_reach(
    terrain: &mut RiverTerrain<'_>,
    nodes: &mut [RiverNode],
    waterfalls: &[bool],
    downstream_surface: f32,
    budget: &mut RiverSedimentBudget,
) {
    let Some(terminal_surface) = nodes.last().map(|node| node.surface) else {
        return;
    };
    if !downstream_surface.is_finite() {
        return;
    }

    let correction = terminal_surface - downstream_surface;
    if correction <= f32::EPSILON {
        return;
    }

    let terminal = nodes.len() - 1;
    let reach_start = waterfalls[..terminal]
        .iter()
        .rposition(|&waterfall| waterfall)
        .map_or(0, |waterfall| waterfall + 1);
    for node in &mut nodes[reach_start..] {
        node.surface -= correction;
        terrain.lower_vertex_exactly(node.vertex, correction, budget);
    }
}

pub(super) fn valid_waterfall_site(
    mesh: &Mesh,
    nodes: &[RiverNode],
    segment: usize,
    drop: f32,
    cross_sections: &[RiverCrossSection],
    environment: WaterfallSiteEnvironment<'_>,
) -> bool {
    planned_waterfall_patch(mesh, nodes, segment, drop, cross_sections, environment)
        .and_then(|patch| {
            complete_waterfall_face(mesh, patch, environment).map(|face| (patch, face))
        })
        .is_some_and(|(patch, face)| {
            !waterfall_face_has_side_bypass(mesh, patch, &face, environment)
        })
}

pub(super) fn planned_waterfall_patch(
    mesh: &Mesh,
    nodes: &[RiverNode],
    segment: usize,
    drop: f32,
    cross_sections: &[RiverCrossSection],
    environment: WaterfallSiteEnvironment<'_>,
) -> Option<WaterfallPatch> {
    let (&upper, &lower) = nodes.get(segment).zip(nodes.get(segment + 1))?;
    if segment == 0
        || drop <= RIVER_SURFACE_OFFSET
        || environment.rejected.contains(&upper.vertex)
        || environment
            .perimeter
            .get(upper.vertex)
            .copied()
            .unwrap_or(true)
        || environment
            .perimeter
            .get(lower.vertex)
            .copied()
            .unwrap_or(true)
        || environment.ocean.get(upper.vertex).copied().unwrap_or(true)
        || environment.ocean.get(lower.vertex).copied().unwrap_or(true)
        || environment.coverage.get(upper.vertex).copied().unwrap_or(0) == 0
        || environment.coverage.get(lower.vertex).copied().unwrap_or(0) == 0
    {
        return None;
    }

    let patch = WaterfallPatch::for_segment(mesh, nodes, segment, drop, cross_sections)?;
    let upper_position = patch.upper_centre;
    let lower_position = mesh.vertices[lower.vertex].truncate();
    let direction = patch.direction;
    let follows_upstream = segment.checked_sub(1).is_none_or(|previous| {
        (upper_position - mesh.vertices[nodes[previous].vertex].truncate())
            .try_normalize()
            .is_some_and(|incoming| incoming.dot(direction) >= 0.0)
    });
    let follows_downstream = nodes.get(segment + 2).is_none_or(|next| {
        (mesh.vertices[next.vertex].truncate() - lower_position)
            .try_normalize()
            .is_some_and(|outgoing| outgoing.dot(direction) >= 0.0)
    });
    if !follows_upstream || !follows_downstream {
        return None;
    }

    Some(patch)
}

pub(super) fn complete_waterfall_face(
    mesh: &Mesh,
    patch: WaterfallPatch,
    environment: WaterfallSiteEnvironment<'_>,
) -> Option<Vec<bool>> {
    let banks = environment
        .coverage
        .iter()
        .enumerate()
        .map(|(vertex, &remaining)| {
            remaining != 0
                && (environment.perimeter.get(vertex).copied().unwrap_or(true)
                    || environment.adjacency[vertex]
                        .iter()
                        .any(|&neighbour| environment.coverage[neighbour] == 0))
        })
        .collect::<Vec<_>>();
    let mut seeds = mesh
        .vertices
        .iter()
        .zip(environment.coverage)
        .map(|(position, &remaining)| {
            remaining != 0 && patch.contains_face_point(position.truncate())
        })
        .collect::<Vec<_>>();
    seeds[patch.upper_vertex] = true;
    let eligible = mesh
        .vertices
        .iter()
        .zip(environment.coverage)
        .map(|(position, &remaining)| {
            remaining != 0 && patch.contains_face_flow_band(position.truncate())
        })
        .collect::<Vec<_>>();
    let face =
        expand_vertex_mask_through_river_to_banks(environment.adjacency, &seeds, &eligible, &banks);
    if face.iter().enumerate().any(|(vertex, &selected)| {
        selected
            && (environment.perimeter.get(vertex).copied().unwrap_or(true)
                || environment.ocean.get(vertex).copied().unwrap_or(true))
    }) {
        return None;
    }

    let (left_bank, right_bank) = face
        .iter()
        .zip(&banks)
        .enumerate()
        .filter(|(_, selected_bank)| *selected_bank.0 && *selected_bank.1)
        .map(|(vertex, _)| patch.local_coordinates(mesh.vertices[vertex].truncate()).1)
        .fold(
            (f32::INFINITY, f32::NEG_INFINITY),
            |(left, right), lateral| (left.min(lateral), right.max(lateral)),
        );
    let minimum_bank_span = (patch.half_width * WATERFALL_SITE_MINIMUM_BANK_SPAN_FRACTION)
        .min(local_edge_length(mesh, environment.adjacency, patch.upper_vertex) * 0.25);
    if left_bank > -minimum_bank_span || right_bank < minimum_bank_span {
        return None;
    }

    Some(face)
}

pub(super) fn waterfall_face_has_side_bypass(
    mesh: &Mesh,
    patch: WaterfallPatch,
    face: &[bool],
    environment: WaterfallSiteEnvironment<'_>,
) -> bool {
    // Search only the immediate waterfall neighbourhood and cap the path
    // length. This catches a short side route around the face without treating
    // a distant confluence or irregular global river topology as a bypass.
    let lateral_limit = patch.lateral_extent() * 1.5;
    let upstream_extent = patch.support_run + 2.0 * WATERFALL_TARGET_EDGE_LENGTH;
    let downstream_extent = patch
        .downstream_extent()
        .min(patch.support_run + patch.half_width);
    let mut local = vec![false; mesh.vertices.len()];
    let mut downstream = vec![false; mesh.vertices.len()];
    let mut distance = vec![u8::MAX; mesh.vertices.len()];
    let mut pending = VecDeque::new();

    for (vertex, (position, &remaining)) in
        mesh.vertices.iter().zip(environment.coverage).enumerate()
    {
        if remaining == 0 || face[vertex] {
            continue;
        }
        let (along, lateral) = patch.local_coordinates(position.truncate());
        if lateral.abs() > lateral_limit || along < -upstream_extent || along > downstream_extent {
            continue;
        }
        local[vertex] = true;
        if along < -f32::EPSILON {
            distance[vertex] = 0;
            pending.push_back(vertex);
        } else if along > f32::EPSILON {
            downstream[vertex] = true;
        }
    }

    while let Some(vertex) = pending.pop_front() {
        if downstream[vertex] {
            return true;
        }
        let next_distance = distance[vertex] + 1;
        if next_distance > WATERFALL_SITE_BYPASS_MAX_HOPS {
            continue;
        }
        for &neighbour in &environment.adjacency[vertex] {
            if local[neighbour] && next_distance < distance[neighbour] {
                distance[neighbour] = next_distance;
                pending.push_back(neighbour);
            }
        }
    }
    false
}

/// Borrow the immutable placement geometry until terrace heights are rebuilt.
#[derive(Clone, Copy)]
struct WaterfallSearch<'a> {
    mesh: &'a Mesh,
    nodes: &'a [RiverNode],
    sections: &'a [RiverCrossSection],
}

impl WaterfallSearch<'_> {
    fn clear(self, relocation: &WaterfallRelocation<'_>, segment: usize, height: f32) -> bool {
        WaterfallPatch::for_segment(self.mesh, self.nodes, segment, height, self.sections)
            .is_some_and(|patch| {
                relocation
                    .patches
                    .iter()
                    .all(|&other| !patch.overlaps_support(other))
            })
    }

    fn can_place(self, relocation: &WaterfallRelocation<'_>, segment: usize, height: f32) -> bool {
        self.clear(relocation, segment, height)
            && !relocation
                .clearance
                .conflicts(relocation.river, self.mesh, self.nodes, segment)
            && relocation.site.is_none_or(|environment| {
                valid_waterfall_site(
                    self.mesh,
                    self.nodes,
                    segment,
                    height,
                    self.sections,
                    environment,
                )
            })
    }

    fn select(
        self,
        relocation: &WaterfallRelocation<'_>,
        drop: WaterfallDrop,
        limit: usize,
        earliest: usize,
        downstream: Option<usize>,
    ) -> Option<usize> {
        let original = drop.segment.min(limit);
        let spacing = |segment| {
            has_downstream_waterfall_spacing(self.nodes, self.sections, segment, downstream)
        };
        (earliest.max(1)..=original)
            .rev()
            .find(|&segment| {
                // A moved face stays in its own flat terrace. Moving across
                // another lip or residual source grade would accumulate a
                // channel-wide elevation deficit or combine unrelated rises.
                (segment == drop.original_segment
                    || (self.nodes[segment].surface - self.nodes[segment + 1].surface).abs()
                        <= f32::EPSILON)
                    && spacing(segment)
                    && self.can_place(relocation, segment, drop.height)
            })
            .or_else(|| {
                // Preserve the coarse pass's foreign-river fallback, while still
                // requiring complete separation from other waterfall supports.
                (relocation.site.is_none()
                    && original > 0
                    && spacing(original)
                    && self.clear(relocation, original, drop.height))
                .then_some(original)
            })
    }

    fn reserve(self, relocation: &mut WaterfallRelocation<'_>, segment: usize, height: f32) {
        let mut patch =
            WaterfallPatch::for_segment(self.mesh, self.nodes, segment, height, self.sections)
                .expect("selected waterfall has a finite support rectangle");
        patch.river = relocation.river as u32;
        relocation.patches.push(patch);
    }
}

impl WaterfallRelocation<'_> {
    /// A receiver can sit well below the terrain at the shared vertex. Merely
    /// snapping that vertex leaves a steep, unmarked edge across the junction.
    /// Keep the correction in the last reach, before bed and bank carving.
    pub(super) fn finish_confluence(
        &mut self,
        mesh: &Mesh,
        nodes: &mut [RiverNode],
        waterfalls: &mut [bool],
        sections: &[RiverCrossSection],
        drops: &[WaterfallDrop],
    ) {
        let Some(section) = sections.last() else {
            return;
        };
        let landing =
            waterfall_reach_length(section.target_half_width.max(WATERFALL_TARGET_EDGE_LENGTH));
        let Some(start) = confluence_approach(nodes, drops, landing) else {
            return;
        };

        let end = nodes.len() - 1;
        let join = nodes[end];
        let previous = waterfalls[..end].iter().rposition(|&fall| fall);
        let search = WaterfallSearch {
            mesh,
            nodes,
            sections,
        };
        // Check straight-line clearance too. A bend can consume the entire
        // landing distance while still sitting beside the receiver.
        let lip = (start + 1..end).rev().find(|&segment| {
            let upper = nodes[segment];
            horizontal_distance(upper, join) >= landing
                && previous.is_none_or(|lip| {
                    has_downstream_waterfall_spacing(nodes, sections, lip, Some(segment))
                })
                && search.can_place(self, segment, upper.surface - join.surface)
        });
        if let Some(lip) = lip {
            search.reserve(self, lip, nodes[lip].surface - join.surface);
            waterfalls[lip] = true;
            for node in &mut nodes[lip + 1..] {
                node.surface = join.surface;
            }
        } else {
            grade_confluence(&mut nodes[start..], landing);
        }
    }
}

fn horizontal_distance(a: RiverNode, b: RiverNode) -> f32 {
    a.position.truncate().distance(b.position.truncate())
}

/// Look for a steep edge inside the landing. Allow two more landing lengths
/// to find a clear site, even if the channels continue alongside one another.
/// Only an unsupported drop inside the junction itself may move with it.
fn confluence_approach(
    nodes: &[RiverNode],
    drops: &[WaterfallDrop],
    landing: f32,
) -> Option<usize> {
    let end = nodes.len().checked_sub(1)?;
    let mut start = end;
    let mut distance = 0.0;
    let mut steep = false;
    let mut upstream_drops = drops.iter().rev().enumerate().peekable();
    for segment in (0..end).rev() {
        if let Some((index, drop)) = upstream_drops.next_if(|(_, drop)| drop.segment == segment)
            && (drop.placed || index > 0 || distance >= landing)
        {
            break;
        }
        let upper = nodes[segment];
        let lower = nodes[segment + 1];
        let length = horizontal_distance(upper, lower);
        if distance < landing {
            steep |= upper.surface - lower.surface
                > length * MAXIMUM_GENTLE_RIVER_GRADE + RIVER_SURFACE_OFFSET;
        }
        start = segment;
        distance += length;
        if (!steep && distance >= landing) || distance >= 3.0 * landing {
            break;
        }
    }
    (steep && start + 1 < end).then_some(start)
}

/// A short or obstructed branch may have no safe bank-to-bank face. Spread
/// the change over the available run, keeping the source and a level outlet.
fn grade_confluence(nodes: &mut [RiverNode], landing: f32) {
    let end = nodes.len() - 1;
    let level = nodes[end].surface;
    let rise = nodes[0].surface - level;
    let run = nodes
        .windows(2)
        .map(|w| horizontal_distance(w[0], w[1]))
        .sum::<f32>();
    let mut flat = landing
        .min(run / 3.0)
        .max(horizontal_distance(nodes[end - 1], nodes[end]));
    let mut distance = 0.0;
    for i in (1..end).rev() {
        distance += horizontal_distance(nodes[i], nodes[i + 1]);
        // An unplaced step can already have a low shelf. End the grade at
        // its upstream edge or the last part of the drop stays on one edge.
        if nodes[i].surface <= level + f32::EPSILON {
            flat = flat.max(distance);
        }
        let fraction = (distance - flat).max(0.0) / (run - flat).max(f32::EPSILON);
        nodes[i].surface = nodes[i].surface.min(level + rise * fraction);
    }
}

pub(super) fn relocate_conflicting_waterfalls(
    mesh: &Mesh,
    nodes: &mut [RiverNode],
    waterfalls: &mut [bool],
    end: usize,
    relocation: &mut WaterfallRelocation<'_>,
    cross_sections: &[RiverCrossSection],
    scratch: &mut Vec<WaterfallDrop>,
) -> bool {
    let end = end.min(nodes.len().saturating_sub(1));
    scratch.clear();
    scratch.extend(
        waterfalls[..end]
            .iter()
            .enumerate()
            .filter_map(|(segment, &fall)| {
                let height = (nodes[segment].surface - nodes[segment + 1].surface).max(0.0);
                (fall && height > RIVER_SURFACE_OFFSET).then_some(WaterfallDrop {
                    segment,
                    original_segment: segment,
                    height,
                    placed: true,
                })
            }),
    );
    if scratch.is_empty() {
        waterfalls[..end].fill(false);
        return true;
    }
    // Unflagged grades include the unfinished source and ocean approaches.
    // They are an independent elevation budget, never disposable waterfall lag.
    let residual_rises: Vec<_> = nodes[..=end]
        .windows(2)
        .zip(&waterfalls[..end])
        .map(|(pair, &fall)| {
            let rise = (pair[0].surface - pair[1].surface).max(0.0);
            if fall && rise > RIVER_SURFACE_OFFSET {
                0.0
            } else {
                rise
            }
        })
        .collect();
    waterfalls[..end].fill(false);
    let search = WaterfallSearch {
        mesh,
        nodes,
        sections: cross_sections,
    };
    let mut upstream_limit = end.saturating_sub(1);
    let mut nearest_downstream = None;
    let mut all_placed = true;
    for index in (0..scratch.len()).rev() {
        let drop = scratch[index];
        let earliest = index
            .checked_sub(1)
            .map_or(1, |previous| scratch[previous].original_segment + 1);
        let selected = search
            .select(
                relocation,
                drop,
                upstream_limit,
                earliest,
                nearest_downstream,
            )
            .inspect(|&segment| search.reserve(relocation, segment, drop.height));
        if let Some(segment) = selected {
            scratch[index].segment = segment;
            scratch[index].placed = true;
            waterfalls[segment] = true;
            upstream_limit = segment.saturating_sub(1);
            nearest_downstream = Some(segment);
        } else {
            scratch[index].placed = false;
            all_placed = false;
        }
    }
    let mut level = nodes[end].surface;
    for segment in (0..end).rev() {
        level += residual_rises[segment];
        for drop in scratch.iter().filter(|drop| {
            if drop.placed {
                drop.segment == segment
            } else {
                drop.original_segment == segment
            }
        }) {
            // An unsupported optional face remains an ordinary sloping water
            // edge at its original position. Keep its full local drop and all
            // successful falls instead of excavating or deleting this river.
            level += drop.height;
        }
        nodes[segment].surface = level.min(nodes[segment].surface);
    }
    all_placed
}

fn has_downstream_waterfall_spacing(
    nodes: &[RiverNode],
    cross_sections: &[RiverCrossSection],
    segment: usize,
    downstream_segment: Option<usize>,
) -> bool {
    let Some(downstream_segment) = downstream_segment else {
        return true;
    };
    if segment >= downstream_segment {
        return false;
    }

    let reach_length = nodes[segment..=downstream_segment]
        .windows(2)
        .map(|pair| horizontal_distance(pair[0], pair[1]))
        .sum::<f32>();
    let reach_half_width = cross_sections
        .get(segment..downstream_segment)
        .into_iter()
        .flatten()
        .map(|section| section.target_half_width)
        .fold(0.0_f32, f32::max);
    reach_length + f32::EPSILON >= waterfall_reach_length(reach_half_width)
}

pub(super) fn river_ocean_entry(
    nodes: &[RiverNode],
    ocean: &[bool],
    _cross_sections: &[RiverCrossSection],
) -> Option<usize> {
    // A below-sea bed in an inland reach is still a river, not a new coastline.
    nodes
        .iter()
        .position(|node| ocean.get(node.vertex).copied().unwrap_or(false))
}

pub(super) fn river_mouth_transition(
    ocean_entry: usize,
    waterfalls: &[bool],
) -> RiverMouthTransition {
    let waterfall_segment = ocean_entry
        .checked_sub(1)
        .filter(|&segment| waterfalls.get(segment).copied().unwrap_or(false));
    RiverMouthTransition {
        waterfall_segment,
        river_mesh_end: ocean_entry,
    }
}

pub(super) fn carve_submerged_river_mouth(
    terrain: &mut RiverTerrain<'_>,
    nodes: &mut [RiverNode],
    waterfalls: &mut [bool],
    mouth: RiverMouthTransition,
    cross_sections: &[RiverCrossSection],
    budget: &mut RiverSedimentBudget,
) -> bool {
    if let Some(waterfall_segment) = mouth.waterfall_segment {
        waterfalls[waterfall_segment] = true;
    }
    waterfalls[mouth.river_mesh_end..].fill(false);

    let mut changed = false;
    for (node_index, node) in nodes.iter_mut().enumerate().skip(mouth.river_mesh_end) {
        let target_surface = -RIVER_SURFACE_OFFSET;
        if node.surface > target_surface + f32::EPSILON {
            node.surface = target_surface;
            changed = true;
        }
        let channel_depth = cross_sections
            .get(node_index)
            .map(|section| section.required_depth)
            .filter(|depth| depth.is_finite() && *depth > 0.0)
            .unwrap_or(RIVER_SURFACE_OFFSET);
        let target_bed = -channel_depth;
        let depth = (terrain.mesh.vertices[node.vertex].z - target_bed).max(0.0);
        changed |= depth > f32::EPSILON;
        terrain.lower_vertex_exactly(node.vertex, depth, budget);
    }
    changed
}

#[derive(Clone, Copy, Debug)]
pub(super) struct DeltaCandidate {
    pub(super) priority: f32,
    pub(super) distance: f32,
    pub(super) vertex: usize,
}

impl PartialEq for DeltaCandidate {
    fn eq(&self, other: &Self) -> bool {
        self.vertex == other.vertex && self.priority.to_bits() == other.priority.to_bits()
    }
}

impl Eq for DeltaCandidate {}

impl PartialOrd for DeltaCandidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for DeltaCandidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.priority
            .total_cmp(&other.priority)
            .then_with(|| other.vertex.cmp(&self.vertex))
    }
}

#[derive(Debug)]
pub(super) struct DeltaScratch {
    pub(super) visited: Vec<u32>,
    pub(super) channel: Vec<u32>,
    pub(super) stamp: u32,
    pub(super) frontier: BinaryHeap<DeltaCandidate>,
}

impl DeltaScratch {
    pub(super) fn new(vertex_count: usize) -> Self {
        Self {
            visited: vec![0; vertex_count],
            channel: vec![0; vertex_count],
            stamp: 0,
            frontier: BinaryHeap::new(),
        }
    }

    pub(super) fn begin(&mut self, nodes: &[RiverNode]) {
        self.frontier.clear();
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.visited.fill(0);
            self.channel.fill(0);
            self.stamp = 1;
        }
        for node in nodes {
            self.channel[node.vertex] = self.stamp;
        }
    }

    pub(super) fn visit(&mut self, vertex: usize) -> bool {
        if self.visited[vertex] == self.stamp {
            return false;
        }
        self.visited[vertex] = self.stamp;
        true
    }

    pub(super) fn is_channel(&self, vertex: usize) -> bool {
        self.channel[vertex] == self.stamp
    }
}

pub(super) fn create_delta(
    terrain: &mut RiverTerrain<'_>,
    nodes: &[RiverNode],
    budget: &mut RiverSedimentBudget,
    max_height: f32,
    edge_length: f32,
    scratch: &mut DeltaScratch,
) {
    let Some(outlet) = nodes.last().map(|node| node.vertex) else {
        return;
    };
    if terrain.mesh.vertices[outlet].z > 0.0 {
        return;
    }

    let valley_budget = budget.carried * 0.7;
    let mut valley_sediment = valley_budget;
    create_alluvial_valley(
        terrain,
        nodes,
        &mut valley_sediment,
        max_height,
        edge_length,
        scratch,
    );
    let valley_deposited = valley_budget - valley_sediment;
    budget.carried -= valley_deposited;
    budget.deposited += valley_deposited;

    let outlet_position = terrain.mesh.vertices[outlet].truncate();
    let approach = nodes
        .get(nodes.len().saturating_sub(8))
        .map_or(outlet_position, |node| {
            terrain.mesh.vertices[node.vertex].truncate()
        });
    let downstream = (outlet_position - approach).normalize_or_zero();
    let radius = edge_length * 18.0;
    let mean_area =
        terrain.control_areas.iter().sum::<f32>() / terrain.control_areas.len().max(1) as f32;
    let allowance = (budget.carried / (96.0 * f64::from(mean_area.max(f32::EPSILON))))
        .max(f64::from(max_height * 0.000_01)) as f32;
    let mouth_height = max_height * 0.0035;
    scratch.begin(nodes);
    scratch.visit(outlet);
    scratch.frontier.push(DeltaCandidate {
        priority: mouth_height,
        distance: 0.0,
        vertex: outlet,
    });

    for _ in 0..384 {
        let Some(candidate) = scratch.frontier.pop() else {
            break;
        };
        let normalized_distance = (candidate.distance / radius).clamp(0.0, 1.0);
        let target_height = mouth_height * (1.0 - normalized_distance)
            - max_height * normalized_distance * normalized_distance * 0.035;
        if !scratch.is_channel(candidate.vertex)
            && terrain.mesh.vertices[candidate.vertex].z < target_height
        {
            let requested =
                (target_height - terrain.mesh.vertices[candidate.vertex].z).min(allowance);
            let deposited =
                terrain.deposit_vertex(candidate.vertex, requested, &mut budget.carried);
            budget.deposited += deposited;
        }
        if budget.carried <= f64::EPSILON {
            break;
        }

        for &neighbour in &terrain.adjacency[candidate.vertex] {
            if !scratch.visit(neighbour) {
                continue;
            }
            let offset = terrain.mesh.vertices[neighbour].truncate() - outlet_position;
            let distance = offset.length();
            if distance > radius {
                continue;
            }
            let alignment = if distance <= f32::EPSILON {
                1.0
            } else {
                offset.dot(downstream) / distance
            };
            if alignment < -0.2 {
                continue;
            }
            let priority = terrain.mesh.vertices[neighbour].z - distance * 0.04
                + alignment.max(0.0) * edge_length;
            scratch.frontier.push(DeltaCandidate {
                priority,
                distance,
                vertex: neighbour,
            });
        }
    }
}

pub(super) fn create_alluvial_valley(
    terrain: &mut RiverTerrain<'_>,
    nodes: &[RiverNode],
    sediment: &mut f64,
    max_height: f32,
    edge_length: f32,
    scratch: &mut DeltaScratch,
) {
    const VALLEY_REACHES: usize = 14;

    let start = nodes.len().saturating_sub(VALLEY_REACHES);
    let valley_width = edge_length * 7.0;
    let bank_freeboard = max_height * 0.0025;
    let lateral_relief = max_height * 0.012;
    let mean_area =
        terrain.control_areas.iter().sum::<f32>() / terrain.control_areas.len().max(1) as f32;
    let allowance = (*sediment / (128.0 * f64::from(mean_area.max(f32::EPSILON))))
        .max(f64::from(max_height * 0.000_01)) as f32;
    scratch.begin(nodes);
    for node in &nodes[start..] {
        if scratch.visit(node.vertex) {
            let target_height = node.surface.max(0.0) + bank_freeboard;
            scratch.frontier.push(DeltaCandidate {
                priority: target_height,
                distance: 0.0,
                vertex: node.vertex,
            });
        }
    }

    for _ in 0..768 {
        let Some(candidate) = scratch.frontier.pop() else {
            break;
        };
        let target_height = candidate.priority;
        if !scratch.is_channel(candidate.vertex)
            && terrain.mesh.vertices[candidate.vertex].z < target_height
        {
            let requested =
                (target_height - terrain.mesh.vertices[candidate.vertex].z).min(allowance);
            terrain.deposit_vertex(candidate.vertex, requested, sediment);
        }
        if *sediment <= f64::EPSILON {
            break;
        }

        for &neighbour in &terrain.adjacency[candidate.vertex] {
            if !scratch.visit(neighbour) {
                continue;
            }
            let step = (terrain.mesh.vertices[candidate.vertex].truncate()
                - terrain.mesh.vertices[neighbour].truncate())
            .length();
            let distance = candidate.distance + step;
            if distance > valley_width {
                continue;
            }
            let previous_distance = candidate.distance / valley_width;
            let normalized_distance = distance / valley_width;
            let additional_relief = lateral_relief
                * (normalized_distance * normalized_distance
                    - previous_distance * previous_distance);
            let priority = candidate.priority - additional_relief;
            scratch.frontier.push(DeltaCandidate {
                priority,
                distance,
                vertex: neighbour,
            });
        }
    }
}

pub(super) fn average_edge_length(mesh: &Mesh, adjacency: &Adjacency) -> f32 {
    let mut total = 0.0_f32;
    let mut count = 0_u32;
    for (vertex, neighbours) in adjacency.iter().enumerate() {
        for &neighbour in neighbours.iter().filter(|&&neighbour| neighbour > vertex) {
            total +=
                (mesh.vertices[vertex].truncate() - mesh.vertices[neighbour].truncate()).length();
            count += 1;
        }
    }
    total / count.max(1) as f32
}

pub(super) fn local_edge_length(mesh: &Mesh, adjacency: &Adjacency, vertex: usize) -> f32 {
    let neighbours = &adjacency[vertex];
    let total = neighbours
        .iter()
        .map(|&neighbour| {
            (mesh.vertices[vertex].truncate() - mesh.vertices[neighbour].truncate()).length()
        })
        .sum::<f32>();
    total / neighbours.len().max(1) as f32
}

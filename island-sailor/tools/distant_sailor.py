"""Build a low-detail sailor in the master's rest pose, before the shared metric transform."""
import math

import bmesh
import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree


FIXED = "Distant fixed colours"
COLOUR_LAYER = "Cloth and skin"
NECK_ATTRIBUTE = "Follows neck"


class Proxy:
    def __init__(self, name, pose_count=0):
        self.name = name
        self.points = []
        self.faces = []
        self.shades = []
        self.neckcloth = range(0)
        self.poses = [[] for _ in range(pose_count)]

    def vertex(self, point, poses=()):
        index = len(self.points)
        self.points.append(point)
        for target, value in zip(self.poses, poses):
            target.append(value)
        return index

    def polygon(self, indices, shade):
        self.faces.append(indices)
        self.shades.append(shade)

    def object(self, scene, material_map, transform, pose_names):
        mesh = bpy.data.meshes.new(self.name)
        mesh.from_pydata([transform(p) for p in self.points], [], self.faces)
        mesh.update()
        if self.neckcloth:
            role = mesh.attributes.new(name=NECK_ATTRIBUTE, type='BOOLEAN', domain='POINT')
            for vertex in self.neckcloth:
                role.data[vertex].value = True
        obj = bpy.data.objects.new(self.name, mesh)
        scene.collection.objects.link(obj)
        colours = mesh.color_attributes.new(name=COLOUR_LAYER, type='FLOAT_COLOR', domain='CORNER')
        slots = {}
        for polygon, source in zip(mesh.polygons, self.shades):
            authored = material_map[source]
            if authored.name == 'Coat cuffs':
                # The rolled collar shares the jacket's per-sailor dye at this distance.
                authored = bpy.data.materials['Coat']
            tint = authored.name in ('Coat', 'Hair', 'Iris')
            material = authored if tint else bpy.data.materials[FIXED]
            if material not in slots:
                slots[material] = len(slots)
                mesh.materials.append(material)
            polygon.material_index = slots[material]
            polygon.use_smooth = authored.name in ('Coat', 'Natural canvas', 'Canvas waistband')
            colour = (1., 1., 1., 1.) if tint else authored.diffuse_color
            for corner in polygon.loop_indices:
                colours.data[corner].color = colour
        if not self.poses:
            mesh.set_sharp_from_angle(angle=math.radians(45))
        if self.poses:
            obj.shape_key_add(name="Basis")
            for name, pose in zip(pose_names, self.poses):
                key = obj.shape_key_add(name=name, from_mix=False)
                key.value = 0.
                for v, p in zip(key.data, pose):
                    v.co = transform(p)
        obj.select_set(True)
        return obj


def fixed_material():
    material = bpy.data.materials.new(FIXED)
    material.use_nodes = True
    material.diffuse_color = (1., 1., 1., 1.)
    bsdf = next(n for n in material.node_tree.nodes if n.type == 'BSDF_PRINCIPLED')
    bsdf.inputs["Roughness"].default_value = .85
    attribute = material.node_tree.nodes.new("ShaderNodeVertexColor")
    attribute.layer_name = COLOUR_LAYER
    material.node_tree.links.new(attribute.outputs["Color"], bsdf.inputs["Base Color"])


def split_sleeve_bends(mesh, positions, faces):
    """Support the rounded shoulder and elbow as the arm turns around an oar."""
    half_span = max(abs(p.y) for p in positions)
    exterior = BVHTree.FromPolygons(positions, [face.vertices for face in faces])
    sleeve = bmesh.new()
    try:
        sleeve.from_mesh(mesh)
        for side in (-1., 1.):
            for fraction in (.25, .36, .53, .71):
                bmesh.ops.bisect_plane(
                    sleeve, geom=[*sleeve.verts, *sleeve.edges, *sleeve.faces],
                    plane_co=(0., side * fraction * half_span, 0.),
                    plane_no=(0., 1., 0.), dist=.0001,
                )
        # A cut through a coarse triangle still lies on its flat chord. Put the
        # shoulder back on the authored crown before skinning the new rings.
        for vertex in sleeve.verts:
            width = abs(vertex.co.y) / half_span
            if .215 < width < .45 and vertex.co.z > .55:
                closest, _, _, _ = exterior.find_nearest(vertex.co)
                vertex.co = closest
        bmesh.ops.triangulate(sleeve, faces=list(sleeve.faces))
        sleeve.to_mesh(mesh)
    finally:
        sleeve.free()


def collapse(proxy, source, budget, include=None, hull=False, ceiling=None, sleeves=False):
    """Reduce one exterior piece, keeping silhouette discontinuities between garments."""
    positions, faces = source
    selected = [p for p in faces if include is None or include(p, positions)]
    verts = sorted({i for face in selected for i in face.vertices})
    mapping = {n: j for j, n in enumerate(verts)}
    shades = list(dict.fromkeys(face.material for face in selected))
    builder = bmesh.new()
    for i in verts:
        builder.verts.new(positions[i])
    builder.verts.ensure_lookup_table()
    if hull:
        result = bmesh.ops.convex_hull(builder, input=list(builder.verts))
        unused = [v for v in result['geom_interior'] + result['geom_unused'] if isinstance(v, bmesh.types.BMVert)]
        bmesh.ops.delete(builder, geom=list(set(unused)), context='VERTS')
    else:
        for face in selected:
            polygon = builder.faces.new([builder.verts[mapping[i]] for i in face.vertices])
            polygon.material_index = shades.index(face.material)
        bmesh.ops.remove_doubles(builder, verts=list(builder.verts), dist=.0001)
    if ceiling is not None:
        bmesh.ops.bisect_plane(
            builder, geom=[*builder.verts, *builder.edges, *builder.faces],
            dist=.0001, plane_co=(0., 0., ceiling), plane_no=(0., 0., 1.),
            clear_outer=True,
        )
    bmesh.ops.triangulate(builder, faces=list(builder.faces))
    mesh = bpy.data.meshes.new("Exterior reduction")
    builder.to_mesh(mesh)
    builder.free()
    intermediate = bpy.data.objects.new("Exterior reduction", mesh)
    bpy.context.scene.collection.objects.link(intermediate)
    modifier = intermediate.modifiers.new("Silhouette reduction", 'DECIMATE')
    modifier.ratio = min(1., budget / max(1, len(mesh.polygons)))
    modifier.use_collapse_triangulate = True
    evaluated = intermediate.evaluated_get(bpy.context.evaluated_depsgraph_get())
    reduced = evaluated.to_mesh()
    if sleeves:
        # Uninterrupted triangles from shoulder to cuff would be skinned only
        # at their ends and cut across the detailed sleeve when the arm bends.
        split_sleeve_bends(reduced, positions, selected)
    remap = {v.index: proxy.vertex(v.co.copy()) for v in reduced.vertices}
    for face in reduced.polygons:
        proxy.polygon([remap[i] for i in face.vertices], shades[face.material_index])
    evaluated.to_mesh_clear()
    bpy.data.objects.remove(intermediate, do_unlink=True)
    bpy.data.meshes.remove(mesh)


def connected_face_components(faces):
    """Yield lists of face indices joined by shared mesh vertices."""
    neighbours = {}
    for index, face in enumerate(faces):
        for vertex in face:
            neighbours.setdefault(vertex, []).append(index)
    seen = set()
    for first in range(len(faces)):
        if first in seen:
            continue
        queue = [first]
        seen.add(first)
        for index in queue:
            for vertex in faces[index]:
                for other in neighbours[vertex]:
                    if other not in seen:
                        seen.add(other)
                        queue.append(other)
        yield sorted(queue)


def wrapped_scarf_vertices(faces, reaches_back):
    """Only the wrap reaches the nape. Both tails and the knot rest on the shirt."""
    for component in connected_face_components(faces):
        vertices = {v for index in component for v in faces[index]}
        if any(reaches_back(v) for v in vertices):
            return vertices
    return set()


def exterior(obj, source):
    """Reduce visible cloth first. A thin reverse face can collapse across its front."""
    points, polygons = source
    facing = obj.data.attributes.get("Turned cloth facing")
    if facing is None:
        return source
    return points, [p for p, tag in zip(polygons, facing.data, strict=True) if not tag.value]


def boundary_edges(faces):
    edges = {}
    for face in faces:
        for a, b in zip(face, (*face[1:], face[0])):
            key = (min(a,b), max(a,b))
            edges[key] = None if key in edges else (a,b)
    return [e for e in edges.values() if e is not None]


def turn_reduced_cloth(proxy, first_face, thickness, include=None):
    selected = [(face, shade) for face, shade in zip(proxy.faces[first_face:], proxy.shades[first_face:])
                if include is None or include(face)]
    border = boundary_edges([face for face, _ in selected])
    if not border:
        return
    inside = {}
    normal = {}
    for face, _ in selected:
        a, b, c = (proxy.points[v] for v in face[:3])
        area = (b-a).cross(c-a)
        for v in face:
            normal[v] = normal.get(v, Vector()) + area
    for v, direction in normal.items():
        inside[v] = proxy.vertex(proxy.points[v] - thickness * direction.normalized())
    for face, shade in selected:
        proxy.polygon([inside[v] for v in reversed(face)], shade)
    for a, b in border:
        proxy.polygon([b, a, inside[a], inside[b]], selected[0][1])


def add_neckcloth(proxy, source):
    points, polygons = source
    faces = [p.vertices for p in polygons]
    for component in connected_face_components(faces):
        part = [polygons[i] for i in component]
        wrap = any(points[i].x < 0. for p in part for i in p.vertices)
        start = len(proxy.points)
        first_face = len(proxy.faces)
        collapse(proxy, (points, part), 28 if wrap else 14)
        turn_reduced_cloth(proxy, first_face, .0055)
        if wrap:
            proxy.neckcloth = range(start, len(proxy.points))


def tuck_shirt_sides(proxy, front_start, shade):
    # Extend the reduced front underneath the coat and down into the waistband.
    # The seated pose can expose its original free edges from below or beside it.
    hem = {}
    centre = proxy.vertex(Vector((.055, 0., .26)))
    for a,b in boundary_edges(proxy.faces[front_start:]):
        for v in (a,b):
            if v in hem:
                continue
            p = proxy.points[v]
            reach = max(0., min(1., (.91-p.z)/.23))
            tuck = max(0., min(1., (-.16-p.z)/.16))
            folded = Vector((p.x-.43*reach, p.y*(1.+.18*reach), p.z-.12*tuck))
            hem[v] = proxy.vertex(folded) if reach else v
        inner_a, inner_b = hem[a], hem[b]
        if inner_a == a and inner_b == b:
            continue
        seam = list(dict.fromkeys((b, a, inner_a, inner_b)))
        proxy.polygon(seam, shade)
        proxy.polygon([inner_b, inner_a, centre], shade)


def add_shirt(proxy, obj, source):
    points, polygons = source
    yoke = obj.data.attributes.get("Sewn shoulder yoke")
    if yoke is None:
        collapse(proxy, source, 56)
        return
    front, backing = [], []
    for polygon, sewn in zip(polygons, yoke.data, strict=True):
        (backing if sewn.value else front).append(polygon)
    # Reducing these as a single surface can erase most of the open jacket's
    # shirt front while preserving complex folds hidden inside the shoulders.
    front_start = len(proxy.faces)
    collapse(proxy, (points, front), 64)
    tuck_shirt_sides(proxy, front_start, front[0].material)
    collapse(proxy, (points, backing), 76)


def barycentric(point, a, b, c):
    u, v, d = b-a, c-a, point-a
    uu, vv, uv = u.dot(u), v.dot(v), u.dot(v)
    determinant = uu*vv - uv*uv
    if determinant < 1e-16:
        return 1., 0., 0.
    bu = (d.dot(u)*vv - d.dot(v)*uv) / determinant
    bv = (d.dot(v)*uu - d.dot(u)*uv) / determinant
    return 1.-bu-bv, bu, bv


def posed_point(point, vertex_ids, basis, poses):
    weights = barycentric(point, *(basis[i] for i in vertex_ids))
    return [point + sum(((pose[i]-basis[i])*w for i,w in zip(vertex_ids,weights)), Vector())
            for pose in poses]


class Surface:
    def __init__(self, positions, polygons):
        # Tessellate n-gons identically to the source mesh.
        from mathutils.geometry import tessellate_polygon
        self.positions = positions
        self.indices = []
        self.colours = []
        for indices, shade in polygons:
            for triangle in tessellate_polygon([[positions[i] for i in indices]]):
                self.indices.append(tuple(indices[j] for j in triangle))
                self.colours.append(shade)
        self.tree = BVHTree.FromPolygons(positions, self.indices, all_triangles=True)

    def hit(self, start, direction):
        point, _, index, _ = self.tree.ray_cast(start, direction)
        if point is None:
            raise ValueError(f"Missed the sailor's surface at {start}")
        return point, self.indices[index], self.colours[index]


def build_head(proxy, body, poses, skin, hair, iris, eye_white, mouth):
    points, faces = body
    polygons = [(p.vertices, p.material) for p in faces
                if min(points[i].z for i in p.vertices) > .90
                and max(abs(points[i].y) for i in p.vertices) < .37]
    surface = Surface(points, polygons)
    # Extra stations at the brow, nose and chin carry the identity of each face preset.
    angles = [-180,-134,-92,-59,-34,-17,0,17,34,59,92,134]
    heights = [1.087,1.158,1.245,1.325,1.426,1.552,1.625,1.726]
    cos_sin = [(math.cos(math.radians(a)), math.sin(math.radians(a))) for a in angles]
    previous = None
    for row, z in enumerate(heights):
        ring = []
        for ca,sa in cos_sin:
            direction = Vector((ca,sa,0.))
            start = Vector((.17,0,z)) + direction*.8
            if row == 0:
                v = Vector((.14+.235*ca,.172*sa,1.042))
                ring.append(proxy.vertex(v, [v]*len(poses)))
            else:
                v, tri, _ = surface.hit(start, -direction)
                ring.append(proxy.vertex(v, posed_point(v, tri, points, poses)))
        if previous:
            for j in range(len(ring)):
                k=(j+1)%len(ring)
                # Hairline sits low at the nape, rises behind the ears and leaves the forehead bare.
                side = .5*(cos_sin[j][0]+cos_sin[k][0])
                low = 1.37 + .25*(side+1)*.5 + .11*max(0., side)
                shade = hair if (z+heights[row-1])*.5 > low else skin
                proxy.polygon([previous[j], previous[k], ring[k], ring[j]], shade)
        previous = ring
    # The upper ring is inside the cap and the neck ring is inside the coat/shirt.
    # Use the same triangles for the coarse skin and the markings draped over it.
    hull = Surface(proxy.points, zip(proxy.faces, proxy.shades))
    proxy.faces = list(hull.indices)
    proxy.shades = list(hull.colours)

    def marking(outline, shade, offset):
        # Clip each source triangle in the facial YZ plane. The resulting pieces
        # retain their supporting triangle's barycentric weights in all twelve poses.
        for tri in hull.indices:
            vertices = [proxy.points[i] for i in tri]
            if min(v.x for v in vertices) < .29:
                continue
            if (vertices[1]-vertices[0]).cross(vertices[2]-vertices[0]).x <= 0.:
                continue
            for a,b in zip(outline, outline[1:]+outline[:1]):
                result = []
                for v,u in zip(vertices, vertices[1:]+vertices[:1]):
                    dv = (b[0]-a[0])*(v.z-a[1])-(b[1]-a[1])*(v.y-a[0])
                    du = (b[0]-a[0])*(u.z-a[1])-(b[1]-a[1])*(u.y-a[0])
                    if dv >= 0.:
                        result.append(v)
                    if (dv<0.) != (du<0.):
                        result.append(v.lerp(u,dv/(dv-du)))
                vertices = result
                if len(vertices)<3:
                    break
            if len(vertices)>=3:
                lift = Vector((offset,0.,0.))
                indices = []
                for v in vertices:
                    values = [p+lift for p in posed_point(v,tri,proxy.points,proxy.poses)]
                    indices.append(proxy.vertex(v+lift,values))
                proxy.polygon(indices,shade)

    for centre in (-.097,.097):
        def almond(width,zt,height):
            return [(centre-width,zt),(centre,zt-height),(centre+width,zt),(centre,zt+height)]
        marking(almond(.060,1.558,.018),eye_white,.003)
        marking(almond(.025,1.558,.014),iris,.005)
        marking(almond(.064,1.601,.009),hair,.004)
    marking([(-.085,1.290),(0.,1.282),(.085,1.290),(0.,1.299)],mouth,.004)


def make_distant(scene, sources, poses, materials, transform, pose_names, foot_ceiling=None):
    def source(prefix):
        return next((obj, geometry) for obj, geometry in sources.items() if obj.name.startswith(prefix))

    def shade(export_name):
        return next(source for source, exported in materials.items() if exported.name == export_name)

    body = Proxy("Distant body")
    head = Proxy("Distant face", len(pose_names))
    first_coat_face = len(body.faces)
    collapse(body, exterior(*source("Short working jacket")), 118, sleeves=True)
    turn_reduced_cloth(body, first_coat_face, .009, lambda f:
                       any(body.points[v].z > .72 and abs(body.points[v].y) < .96 for v in f))
    shirt_obj, shirt = source("Pullover shirt")
    add_shirt(body, shirt_obj, shirt)
    collapse(body, source("Slop trousers")[1], 92, lambda p, _: "inside" not in p.material.name)
    collapse(body, source("Knitted cap")[1], 44)
    add_neckcloth(body, exterior(*source("Neckerchief")))

    _, cuffs = source("Shirt • wristbands")
    # This piece also contains the wool wrist folds. Just the upper collar is
    # needed here, over the shirt yoke and beneath the turning neckcloth.
    shirt_width = max(abs(p.y) for p in shirt[0])
    first_collar_face = len(body.faces)
    collapse(body, exterior(*source("Jacket • folded cuffs")), 28,
             lambda face, points: all(abs(points[i].y) < shirt_width for i in face.vertices))
    turn_reduced_cloth(body, first_collar_face, .007)
    first_linen_face = len(body.faces)
    collapse(body, exterior(*source("Shirt • turn-down collar")), 6)
    turn_reduced_cloth(body, first_linen_face, .005)
    body_object, person = source("Person •")
    for side in (-1., 1.):
        def wrist(polygon, points):
            return all(side * points[i].y > 0. for i in polygon.vertices)

        cuff_start = min(side * p.y for p in cuffs[0] if side * p.y > 0.)
        def hand(polygon, points):
            return all(side * points[i].y > cuff_start for i in polygon.vertices)

        def ankle_and_foot(polygon, points):
            # Include the native ankle up under the hem. Keeping the concave
            # instep prevents the toe from forming a ramp up through the slops.
            vertices = [points[i] for i in polygon.vertices]
            return (all(side * v.y > 0. and v.z < -2.01 for v in vertices)
                    and min(v.z for v in vertices) < -2.63)

        collapse(body, cuffs, 14, wrist, hull=True)
        collapse(body, person, 25, hand, hull=True)
        collapse(body, person, 48, ankle_and_foot, ceiling=foot_ceiling)

    build_head(
        head, person, poses[body_object], shade("Complexion - warm ochre"),
        shade("Hair"), shade("Iris"), shade("Eyes - warm ivory"), shade("Madder-brown neckcloth"),
    )
    fixed_material()
    for proxy in (body, head):
        proxy.object(scene, materials, transform, pose_names)

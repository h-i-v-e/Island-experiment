"""Make a skinned distance copy of a tailored Studio outfit in its rest pose."""

import math

import bmesh
import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree
from mathutils.geometry import barycentric_transform

from distant_tricorn import tailor_hat


# Reduce separate layers before batching so thin garments and skin never collapse
# into one another. Source artists can override a piece with "LOD triangles".
BUDGETS = {
    'frock coat body and sleeves': 345,
    'vented frock skirt': 245,
    'pointed buff silk waistcoat': 54,
    'fawn fall-front knee breeches': 92,
    'knitted ivory stockings': 66,
    'calfskin latchet shoes': 48,
    'dark welted soles': 24,
    'stacked shoe heels': 16,
    'crimson turned cuff': 22,
    'linen wristbands': 24,
    'wrapped linen cravat': 30,
    'tucked shirt collar': 12,
    'gathered linen shirt': 0,  # Covered by the coat and waistcoat, including in seated poses.
    'frock front facing': 0,
    'velvet facings': 0,
    'breeches fall': 0,
    'breeches knee garters': 0,
    'black shoe tongues': 0,
    'scalloped pocket flap': 0,
    'worked silk buttonholes': 0,
    'crossbelt and buckle': 72,
    'leather sword frog': 12,
    'face and neck': 156,
    'hands and body': 195,
    'eye •': 12,
    'brow •': 6,
    'fitted hairline': 48,
    'temple rolls and tied queue': 72,
    'cocked hat': 124,
}


def triangle_budget(obj):
    if 'LOD triangles' in obj:
        return max(0, int(obj['LOD triangles']))
    label = obj.name.casefold()
    for part, count in BUDGETS.items():
        if part in label:
            return count
    if any(trim in label for trim in ('braid', 'button', 'buckles')):
        return 0
    # A new, unnamed garment still contributes its main silhouette.
    obj.data.calc_loop_triangles()
    return min(60, len(obj.data.loop_triangles))


def exterior_mesh(obj):
    mesh = bmesh.new()
    mesh.from_mesh(obj.data)
    bmesh.ops.remove_doubles(mesh, verts=list(mesh.verts), dist=.00001)
    label = obj.name.casefold()
    if 'hands and body' in label:
        # Only the two hands emerge from these full-coverage garments.
        bmesh.ops.delete(mesh, geom=[v for v in mesh.verts if abs(v.co.x) < .45], context='VERTS')
    mesh.to_mesh(obj.data)
    mesh.free()


def reskin(source, obj):
    # Sample the original bind weights at the reduced surface. Decimating
    # across a long sleeve would otherwise average a wrist into its shoulder.
    original = source.data
    original.calc_loop_triangles()
    triangles = [t.vertices[:] for t in original.loop_triangles]
    points = [v.co.copy() for v in original.vertices]
    tree = BVHTree.FromPolygons(points, triangles, all_triangles=True)
    for vertex in obj.data.vertices:
        hit, _, index, _ = tree.find_nearest(vertex.co)
        tri = triangles[index]
        basis = [Vector((1.,0.,0.)), Vector((0.,1.,0.)), Vector((0.,0.,1.))]
        bary = barycentric_transform(hit, *(points[i] for i in tri), *basis)
        weights = {}
        for i, factor in zip(tri, bary):
            for g in original.vertices[i].groups:
                weights[g.group] = weights.get(g.group, 0.) + max(0.,factor) * g.weight
        keep = sorted(((k,w) for k,w in weights.items() if w>0),key=lambda item:-item[1])[:4]
        total = sum(w for _,w in keep)
        if not total:
            raise ValueError(f'{source.name} has an unweighted distant vertex')
        for group in [g.group for g in vertex.groups]:
            obj.vertex_groups[group].remove([vertex.index])
        for i, weight in keep:
            obj.vertex_groups[i].add([vertex.index],weight/total,'REPLACE')


def tailor_coat(source, obj):
    """Sample the outer wool in separate body and sleeve sections at the joints."""
    verts, faces = [], []

    def strip(rows, closed=False, invert=False):
        start = len(verts)
        width = len(rows[0])
        for row in rows:
            verts.extend(row)
        for j in range(len(rows)-1):
            for i in range(width if closed else width-1):
                a, b = start+j*width+i, start+j*width+(i+1)%width
                face = (a,b,b+width,a+width)
                faces.append(face[::-1] if invert else face)

    bind_surface = BVHTree.FromPolygons(
        [v.co for v in source.data.vertices], [p.vertices[:] for p in source.data.polygons])
    def outer(origin, direction, fallback):
        co, _, _, _ = bind_surface.ray_cast(origin,direction)
        return co if co is not None and (co-fallback).length < .079 else fallback

    # The open fronts follow the authored cutaway. The last row turns over
    # the top of the shoulder towards the narrow collar. The side at the
    # armpit is covered by the sleeve and cannot use a ray along the arm.
    rows = []
    for z,rx,ry,cy,opening in [
        (.988,.207,.162,-.054,.47), (1.033,.199,.161,-.052,.38),
        (1.115,.184,.151,-.041,.32), (1.235,.193,.169,-.030,.28),
        (1.345,.196,.173,-.026,.31), (1.422,.205,.170,-.020,.34),
        (1.472,.195,.119,-.010,.45), (1.506,.064,.084,-.034,.82),
        (1.490,.040,.041,-.033,.82),
    ]:
        row = []
        for i in range(19):
            angle = opening + (math.tau-2*opening)*i/18
            offset = Vector((rx*math.sin(angle), -ry*math.cos(angle), 0.))
            center = Vector((0.,cy,z))
            fallback = center+offset
            direction = offset.normalized()
            # The horizontal sections at the shoulder continue directly
            # inside the sleeve; the rest samples the actual coat surface.
            if abs(direction.x) > .77 and z>1.38 or rx<.07:
                row.append(fallback)
            else:
                row.append(outer(center+direction*.32,-direction,fallback))
        rows.append(row)
    strip(rows)
    # One ring on each side of the shoulder, elbow and wrist keeps the
    # retargeted skin field local through the whole movement.
    for side in (-1.,1.):
        rows=[]
        for x,cy,cz,ry,rz in [
            (.148,.022,1.435,.095,.084),(.198,.026,1.443,.087,.081),
            (.255,.037,1.444,.077,.073),(.338,.048,1.448,.071,.070),
            (.407,.057,1.457,.060,.064),(.449,.058,1.457,.057,.059),
            (.49,.056,1.457,.058,.059),(.594,.055,1.46,.059,.057),
            (.689,.056,1.465,.055,.049),(.717,.054,1.469,.049,.044),
        ]:
            row=[]
            center=Vector((side*x,cy,cz))
            for i in range(9):
                angle=math.tau*i/9
                offset=Vector((0.,ry*math.cos(angle),rz*math.sin(angle)))
                direction=offset.normalized()
                row.append(outer(center+direction*.22,-direction,center+offset))
            rows.append(row)
        strip(rows,closed=True,invert=side<0)
    new=bpy.data.meshes.new('Tailored frock exterior')
    new.from_pydata(verts,[],faces)
    new.materials.append(source.data.materials[0])
    new.update()
    for polygon in new.polygons:
        polygon.use_smooth = True
    new.set_sharp_from_angle(angle=math.radians(50))
    old=obj.data
    obj.data=new
    for group in source.vertex_groups:
        obj.vertex_groups.new(name=group.name)
    bpy.data.meshes.remove(old)


def distance_copy(source):
    budget = triangle_budget(source)
    if not budget:
        return None
    obj = source.copy()
    obj.data = source.data.copy()
    bpy.context.scene.collection.objects.link(obj)
    if 'coat body and sleeves' in source.name or source.name.startswith('Cocked hat'):
        if source.name.startswith('Cocked hat'):
            tailor_hat(source, obj)
        else:
            tailor_coat(source, obj)
        reskin(source, obj)
        return obj
    exterior_mesh(obj)
    obj.data.calc_loop_triangles()
    count = len(obj.data.loop_triangles)
    if count > budget:
        # Simplify the bind mesh before the armature can displace any vertices.
        modifier = obj.modifiers.new('Distance silhouette', 'DECIMATE')
        modifier.ratio = budget / count
        modifier.use_collapse_triangulate = True
        obj.modifiers.move(len(obj.modifiers) - 1, 0)
        bpy.context.view_layer.objects.active = obj
        bpy.ops.object.modifier_apply(modifier=modifier.name)
    if 'crossbelt and buckle' in source.name:
        # The continuous far wool spans the shallow folds under this narrow belt.
        for v in obj.data.vertices:
            outward = Vector((v.co.x, v.co.y + .03, 0.))
            v.co += outward.normalized() * .006
    mesh = bmesh.new()
    mesh.from_mesh(obj.data)
    bmesh.ops.delete(mesh, geom=[v for v in mesh.verts if not v.link_faces], context='VERTS')
    mesh.to_mesh(obj.data)
    mesh.free()
    reskin(source, obj)
    return obj

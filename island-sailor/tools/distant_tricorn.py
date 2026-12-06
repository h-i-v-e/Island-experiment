"""A solid distant tricorn with the authored three points and bound rim."""
import math

import bmesh
import bpy
from mathutils import Vector


def tailor_hat(source, obj):
    # The authored crown, cocked brim and cockade are separate connected shells.
    # Trace cross-sections through the two broad shells; the cockade is subpixel.
    mesh = bmesh.new()
    try:
        mesh.from_mesh(source.data)
        remaining = set(mesh.faces)
        shells = []
        while remaining:
            faces = [remaining.pop()]
            for face in faces:
                for edge in face.edges:
                    for neighbor in edge.link_faces:
                        if neighbor in remaining:
                            remaining.remove(neighbor)
                            faces.append(neighbor)
            edges = {edge for face in faces for edge in face.edges}
            # Several vertices along the welt share the same height. Use the authored
            # edge order to resolve equal section samples consistently across exports.
            shells.append([(e.verts[0].co.copy(), e.verts[1].co.copy())
                           for e in sorted(edges, key=lambda edge: edge.index)])
    finally:
        mesh.free()
    brim, crown = sorted(shells, key=lambda shell: max(p.x for e in shell for p in e) - min(p.x for e in shell for p in e), reverse=True)[:2]
    # The original crown is oval and offset towards the back of the brim.
    xs = [p.x for e in crown for p in e]
    ys = [p.y for e in crown for p in e]
    center = Vector(((min(xs)+max(xs))*.5,(min(ys)+max(ys))*.5,0.))

    def profile(edges, angle):
        direction = Vector((math.sin(angle),-math.cos(angle),0.))
        perpendicular = Vector((direction.y,-direction.x,0.))
        section = []
        for a,b in edges:
            d0 = (a-center).dot(perpendicular)
            d1 = (b-center).dot(perpendicular)
            if abs(d0-d1)<1.e-9 or d0*d1>1.e-10:
                continue
            p = a.lerp(b,max(0.,min(1.,d0/(d0-d1))))
            if (p-center).dot(direction)>0.:
                section.append(p)
        return section

    verts, faces, slots = [], [], []
    materials = list(source.data.materials)
    felt = next(i for i,m in enumerate(materials) if 'felt' in m.name.lower())
    binding = next(i for i, material in enumerate(materials)
                   if 'binding' in material.name.lower() or 'gold' in material.name.lower())
    def ring(points):
        start=len(verts)
        verts.extend(points)
        return list(range(start,len(verts)))
    def stitch(lower,upper,mat):
        for i in range(len(lower)):
            j=(i+1)%len(lower)
            faces.append((lower[i],lower[j],upper[j],upper[i]))
            slots.append(mat)

    roots, braid, outside, underneath = [], [], [], []
    for i in range(12):
        outline=profile(brim,math.tau*i/12)
        root=min(outline,key=lambda p:(p.x-center.x)**2+(p.y-center.y)**2)
        tip=max(outline,key=lambda p:p.z)
        roots.append(root)
        outside.append(tip)
        braid.append(tip.lerp(root,.095))
        underneath.append(tip-Vector((0,0,.0038)))
    base, inside, lip, under = [ring(row) for row in (roots,braid,outside,underneath)]
    stitch(base,inside,felt)
    stitch(inside,lip,binding)
    stitch(lip,under,binding)
    stitch(under,base,felt)

    band, shoulder, dome = [], [], []
    for i in range(8):
        outline = profile(crown,math.tau*i/8)
        floor = min(p.z for p in outline)
        height = max(p.z for p in outline)-floor
        for t,row in ((.08,band),(.70,shoulder),(.96,dome)):
            near = min(outline,key=lambda p:abs(p.z-(floor+height*t)))
            row.append(near)
    low, mid, top = [ring(row) for row in (band,shoulder,dome)]
    stitch(low,mid,felt)
    stitch(mid,top,felt)
    faces += [tuple(reversed(low)),tuple(top)]
    slots += [felt,felt]

    data=bpy.data.meshes.new('Distant cocked hat')
    data.from_pydata(verts,[],faces)
    for mat in materials:data.materials.append(mat)
    for f,slot in zip(data.polygons,slots):f.material_index=slot
    bm=bmesh.new()
    try:
        bm.from_mesh(data)
        bmesh.ops.recalc_face_normals(bm,faces=bm.faces)
        bm.to_mesh(data)
    finally:
        bm.free()
    data.update()
    old=obj.data
    obj.data=data
    bpy.data.meshes.remove(old)
    for group in source.vertex_groups:
        obj.vertex_groups.new(name=group.name)

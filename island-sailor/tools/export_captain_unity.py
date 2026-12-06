"""Export a rigged Studio character with camera-selectable head and body at both LODs.

blender -b captain.blend --python-exit-code 1 -P export_captain_unity.py -- Captain.fbx
The output name sets the costume name, e.g. Marine.fbx. Both LODs share one colour palette.
"""

import sys
from pathlib import Path

import bmesh
import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
from distant_uniform import distance_copy
from export_sailor_unity import srgb_byte, write_palette


def surface(material, costume):
    shader = next(n for n in material.node_tree.nodes if n.type == 'BSDF_PRINCIPLED')
    colour = shader.inputs['Base Color'].default_value
    swatch = tuple(srgb_byte(value) for value in colour[:3])
    if shader.inputs['Metallic'].default_value >= .15:
        finish = 'Captain Brass' if costume == 'Captain' else f'{costume} Metal'
    elif shader.inputs['Roughness'].default_value < .52:
        finish = f'{costume} Polished'
    else:
        finish = f'{costume} Matte'
    return swatch, finish


def apply_swatches(obj, surfaces, palette, finishes, single_finish=None):
    mesh = obj.data
    slots = [(swatch, single_finish or finish) for swatch, finish in (surfaces[m] for m in mesh.materials)]
    used = list(dict.fromkeys(finish for _, finish in slots))
    # Unity samples UV0. Artists may add UV maps to individual garments in the master.
    while mesh.uv_layers:
        mesh.uv_layers.remove(mesh.uv_layers[0])
    uv = mesh.uv_layers.new(name='Uniform palette')
    for polygon in mesh.polygons:
        swatch, finish = slots[polygon.material_index]
        for loop in polygon.loop_indices:
            uv.data[loop].uv = (palette[swatch], .5)
        polygon.material_index = used.index(finish)
    # Save assignments before Blender clears the material slots.
    indices = [p.material_index for p in mesh.polygons]
    mesh.materials.clear()
    for finish in used:
        mesh.materials.append(finishes[finish])
    for polygon, index in zip(mesh.polygons, indices):
        polygon.material_index = index


def combine(objects, name):
    bpy.ops.object.select_all(action='DESELECT')
    for obj in objects:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = objects[0]
    if len(objects) > 1:
        bpy.ops.object.join()
    result = bpy.context.active_object
    result.name = name
    result.data.name = name
    surface_mesh = bmesh.new()
    try:
        surface_mesh.from_mesh(result.data)
        bmesh.ops.triangulate(surface_mesh, faces=list(surface_mesh.faces))
        surface_mesh.to_mesh(result.data)
    finally:
        surface_mesh.free()
    result.data.update()
    return result


def export(path):
    scene = bpy.context.scene
    rig, = (obj for obj in scene.objects if obj.type == 'ARMATURE')
    # Garment profiles and joint weights are fitted in bind space, even if
    # the artist last saved the master while inspecting an animated pose.
    rig.data.pose_position = 'REST'
    bpy.context.view_layer.update()
    # Independently animated props keep their handoffs and visibility in a separate asset.
    meshes = sorted((o for o in scene.objects if o.type == 'MESH' and not o.get('Animated accessory')),
                    key=lambda o: o.name)
    groups = {key: [o for o in meshes if o.get('Camera group') == key] for key in ('Head', 'Uniform')}
    if not all(groups.values()) or sum(map(len, groups.values())) != len(meshes):
        raise ValueError('Assign each costume mesh to the Head or Uniform camera group.')
    materials = {m for obj in meshes for m in obj.data.materials}
    costume = path.stem
    surfaces = {material: surface(material, costume) for material in materials}
    swatches = sorted({colour for colour, _ in surfaces.values()})
    width = 1 << (len(swatches) - 1).bit_length()
    write_palette(path.with_name(path.stem + 'Palette.png'), swatches, width)
    palette = {swatch: (i + .5) / width for i, swatch in enumerate(swatches)}
    finishes = {name: bpy.data.materials.new(name) for name in sorted({f for _, f in surfaces.values()})}
    far = {}
    matte = f'{costume} Matte'
    for name, parts in groups.items():
        far[name] = [reduced for source in parts if (reduced := distance_copy(source)) is not None]
        for obj in far[name]:
            apply_swatches(obj, surfaces, palette, finishes, single_finish=matte)
    for obj in meshes:
        apply_swatches(obj, surfaces, palette, finishes)
    rendered = [combine(parts, f'{costume} {name}') for name, parts in groups.items()]
    rendered.extend(combine(parts, f'Distant {costume} {name}') for name, parts in far.items())
    bpy.ops.object.select_all(action='DESELECT')
    for obj in [rig, *rendered]:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = rig
    status = bpy.ops.export_scene.fbx(
        filepath=str(path), use_selection=True, object_types={'MESH', 'ARMATURE'},
        axis_forward='-Z', axis_up='Y', apply_scale_options='FBX_SCALE_UNITS',
        mesh_smooth_type='FACE', use_mesh_modifiers=False, add_leaf_bones=False,
        bake_anim=False, use_custom_props=False,
    )
    if status != {'FINISHED'}:
        raise RuntimeError(f'FBX export failed: {status}')


if __name__ == '__main__':
    args = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    if len(args) != 1 or Path(args[0]).suffix.lower() != '.fbx':
        raise SystemExit('Supply one destination ending in .fbx after --')
    export(Path(args[0]).resolve())

"""Export the master character, including its 12 authored face presets.

Run with Blender's bundled Python:
    blender -b sailor.blend --python-exit-code 1 -P export_sailor.py -- sailor.glb
"""
import sys
from typing import NamedTuple
from pathlib import Path

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
from distant_sailor import make_distant


HEIGHT_METRES = 1.80
FACE_NAMES = tuple(f"Face {number:02d}" for number in range(1, 13))
MATERIAL_NAMES = {
    "Sailor | Weathered indigo broadcloth": "Coat",
    "Sailor | Indigo binding": "Coat trim",
    "Sailor | Cuff reverse • indigo kersey": "Coat cuffs",
    "Eyes • hazel": "Iris",
    "Eyes • limbal rim": "Limbal ring",
    "Hair • umber": "Hair",
    "Hair • brows": "Brows",
}


class Polygon(NamedTuple):
    vertices: tuple
    material: object
    smooth: bool


def read_geometry(obj, graph, with_faces):
    evaluated = obj.evaluated_get(graph)
    mesh = evaluated.to_mesh()
    try:
        points = [evaluated.matrix_world @ v.co for v in mesh.vertices]
        if not with_faces:
            return points
        polygons = [
            Polygon(tuple(p.vertices), mesh.materials[p.material_index].original, p.use_smooth)
            for p in mesh.polygons
        ]
        return points, polygons
    finally:
        evaluated.to_mesh_clear()


def source_geometry():
    master = bpy.data.collections["Sailor"]
    root = master.objects["Sailor • character"]
    bpy.context.window.scene = next(scene for scene in bpy.data.scenes if root.name in scene.objects)
    objects = sorted((o for o in master.all_objects if o.type == "MESH"), key=lambda o: o.name)
    moving = [obj for obj in objects if obj.data.shape_keys]
    for obj in moving:
        names = tuple(k.name for k in obj.data.shape_keys.key_blocks[1:])
        if names != FACE_NAMES:
            raise ValueError(f"{obj.name}: expected authoring keys {FACE_NAMES}, found {names}")

    def set_preset(number):
        root["Face preset"] = number
        root.update_tag()
        bpy.context.view_layer.update()
        return bpy.context.evaluated_depsgraph_get()

    graph = set_preset(0)
    sources = {o: read_geometry(o, graph, True) for o in objects}
    shapes = {obj: [] for obj in moving}
    for number in range(1, len(FACE_NAMES) + 1):
        graph = set_preset(number)
        for obj in moving:
            pose = read_geometry(obj, graph, False)
            if len(pose) != len(sources[obj][0]):
                raise ValueError(f"{obj.name}: topology changes at face {number}")
            shapes[obj].append(pose)
    set_preset(0)
    return sources, shapes


def export_material(source):
    # Source palette controls feed Blender corner colours. Preserve their neutral
    # linear factors as ordinary PBR materials for downstream per-character dyes.
    name = MATERIAL_NAMES.get(source.name, source.name.removeprefix("Sailor | ").replace(" • ", " - "))
    if name in bpy.data.materials:
        bpy.data.materials[name].name = f"Authoring • {name}"
    result = bpy.data.materials.new(name)
    result.use_nodes = True
    nodes = source.node_tree.nodes
    source_bsdf = next(node for node in nodes if node.type == 'BSDF_PRINCIPLED')
    result_bsdf = next(node for node in result.node_tree.nodes if node.type == 'BSDF_PRINCIPLED')
    base = source_bsdf.inputs["Base Color"]
    colour = tuple(source.diffuse_color if base.is_linked else base.default_value)
    result.diffuse_color = colour
    result_bsdf.inputs["Base Color"].default_value = colour
    for name in ("Roughness", "Metallic"):
        result_bsdf.inputs[name].default_value = source_bsdf.inputs[name].default_value
    result.use_backface_culling = source.use_backface_culling
    return result


class MeshGroup:
    def __init__(self, name, moving):
        self.name = name
        self.positions = []
        self.faces = []
        self.materials = {}
        self.slots = []
        self.smooth = []
        self.poses = [[] for _ in FACE_NAMES] if moving else []

    def consume(self, base, poses, faces):
        remap = {}
        for face in faces:
            for i in face.vertices:
                if i not in remap:
                    remap[i] = len(self.positions)
                    self.positions.append(base[i])
                    for positions, pose in zip(self.poses, poses):
                        positions.append(pose[i])
            self.faces.append([remap[i] for i in face.vertices])
            slot = self.materials.setdefault(face.material, len(self.materials))
            self.slots.append(slot)
            self.smooth.append(face.smooth)

    def make_object(self, collection, materials, transform):
        mesh = bpy.data.meshes.new(self.name)
        mesh.from_pydata([transform(p) for p in self.positions], [], self.faces)
        mesh.update()
        for mat in self.materials:
            mesh.materials.append(materials[mat])
        for polygon, slot, smooth in zip(mesh.polygons, self.slots, self.smooth):
            polygon.material_index = slot
            polygon.use_smooth = smooth
        obj = bpy.data.objects.new(self.name, mesh)
        collection.objects.link(obj)
        if self.poses:
            obj.shape_key_add(name="Basis")
            for name, points in zip(FACE_NAMES, self.poses):
                key = obj.shape_key_add(name=name, from_mix=False)
                key.value = 0.0
                for vertex, pt in zip(key.data, points):
                    vertex.co = transform(pt)
        return obj


def prepare_model(distant_foot_height=None):
    sources, shape_positions = source_geometry()
    static = MeshGroup("Body and clothing", False)
    dynamic = MeshGroup("Face", True)
    floor = min(p.z for pts, _ in sources.values() for p in pts)
    ceiling = max(p.z for pts, _ in sources.values() for p in pts)
    scale = HEIGHT_METRES / (ceiling - floor)

    def transform(p):
        # Blender's glTF exporter maps (x,y,z) -> (x,z,-y); source front is +X.
        return (p.y * scale, -p.x * scale, (p.z - floor) * scale)

    for obj, (base, faces) in sources.items():
        poses = shape_positions.get(obj, [])
        moved = {i for pose in poses for i, (a,b) in enumerate(zip(base, pose))
                 if (a-b).length_squared > 1e-14}
        fixed_faces = []
        moving_faces = []
        # Keep smooth surfaces connected so their normals can be accumulated across faces.
        keep_together = bool(moved) and any(face.smooth for face in faces)
        for face in faces:
            if keep_together or moved.intersection(face.vertices):
                moving_faces.append(face)
            else:
                fixed_faces.append(face)
        static.consume(base, [], fixed_faces)
        dynamic.consume(base, poses, moving_faces)

    scene = bpy.data.scenes.new("Sailor export")
    bpy.context.window.scene = scene
    # Cache source-material references before renaming the authoring slots.
    materials = {mat: export_material(mat) for mat in dict.fromkeys((*static.materials, *dynamic.materials))}
    for group in (static, dynamic):
        group.make_object(scene.collection, materials, transform).select_set(True)
    if not dynamic.faces:
        raise ValueError("No facial movement was found when evaluating the Blender preset control")
    foot_ceiling = None if distant_foot_height is None else floor + distant_foot_height / scale
    make_distant(scene, sources, shape_positions, materials, transform, FACE_NAMES, foot_ceiling)
    return scene


def export(path):
    prepare_model()
    result = bpy.ops.export_scene.gltf(
        filepath=str(path), export_format='GLB', use_selection=True, use_active_scene=True,
        export_yup=True, export_animations=False, export_cameras=False, export_lights=False,
        export_apply=False, export_morph=True, export_morph_normal=True, export_normals=True,
        export_texcoords=False, export_vertex_color='MATERIAL', export_try_sparse_sk=True,
    )
    if result != {'FINISHED'}:
        raise RuntimeError(f"Blender glTF export returned {result}")


if __name__ == "__main__":
    args = sys.argv[sys.argv.index("--")+1:] if "--" in sys.argv else []
    if len(args) != 1 or Path(args[0]).suffix.lower() != ".glb":
        raise SystemExit("Supply one destination ending in .glb after --")
    export(Path(args[0]).resolve())

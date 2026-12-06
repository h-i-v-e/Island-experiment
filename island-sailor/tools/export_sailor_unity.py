"""Build Unity's skinned Studio Sailor FBX, materials and distant palette.

    blender -b sailor.blend --python-exit-code 1 -P export_sailor_unity.py -- Sailor.fbx
"""
import json
import struct
import sys
import zlib
from pathlib import Path

import bmesh
import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
from distant_sailor import COLOUR_LAYER, FIXED, NECK_ATTRIBUTE, wrapped_scarf_vertices
from export_sailor import FACE_NAMES, prepare_model


PREFIX = "Studio_"
BODY = ("Body and clothing", "Distant body")
FACE = ("Face", "Distant face")

# Joint centres in the authored 1.8 m T-pose, X across, -Y forwards and Z up.
# The hierarchy follows the crew's Humanoid rig. The middle fingers use names
# Unity detects when it creates the Avatar from the FBX.
HIPS = (0., -.035, .905)
SPINE = (0., -.034, 1.014)
CHEST = (0., -.022, 1.208)
UPPER_CHEST = (0., .018, 1.370)
NECK = (0., -.026, 1.475)
HEAD = (0., -.049, 1.560)
CLAVICLE = (.065, .018, 1.477)
SHOULDER = (.186, .030, 1.463)
ELBOW = (.433, .069, 1.457)
WRIST = (.700, .059, 1.472)
# Authoring deformation landmarks converted from the master's Blender units.
ARM_REFIT_START = .426027728
ARM_REFIT_WRIST = .698951741
ARM_REFIT_PIVOT = (.900550557, .059910149, 1.469828517)
ARM_SOURCE_SCALE = .3328341623606183
ARM_REACH_START, ARM_REACH_ELBOW, ARM_REACH_CUFF = (
    distance * ARM_SOURCE_SCALE for distance in (.70, 1.30, 2.170)
)
HIP = (.110, -.029, .858)
KNEE = (.123, -.030, .435)
ANKLE = (.133, .008, .085)
BALL = (.133, -.158, .024)
TOE = (.133, -.257, .024)
FINGERS = (
    ("Thumb", ((.732, .027, 1.460), (.760, .009, 1.453), (.787, .002, 1.450), (.813, -.002, 1.450))),
    ("IndexFinger", ((.786, .030, 1.488), (.831, .024, 1.490), (.867, .022, 1.489), (.901, .021, 1.486))),
    ("Finger", ((.784, .081, 1.485), (.826, .085, 1.486), (.861, .086, 1.486), (.893, .082, 1.483))),
)
FINGER_TIPS = {"IndexFinger": (.923, .021, 1.484), "Finger": (.915, .081, 1.481)}


def finger_name(name, index, suffix):
    if name == "Finger":
        hand = "Right" if suffix else "Left"
        return f"{hand}HandMiddle{index}"
    return f"{name}_{index:02d}{suffix}"


def add_chain(armature, joints, side=1):
    for name, parent, head, tail in joints:
        bone = armature.edit_bones.new(PREFIX + name)
        bone.head = (side * head[0], head[1], head[2])
        bone.tail = (side * tail[0], tail[1], tail[2])
        if parent:
            bone.parent = armature.edit_bones[PREFIX + parent]


def make_armature(scene, hand_scale=1., extra_arm_reach=0.):
    """Build the Studio skeleton with optional extra arm reach in metres."""
    def fit(point):
        return refit_arm(point, hand_scale, extra_arm_reach)

    data = bpy.data.armatures.new("Studio Skeleton")
    rig = bpy.data.objects.new("Studio Armature", data)
    scene.collection.objects.link(rig)
    bpy.context.view_layer.objects.active = rig
    rig.select_set(True)
    bpy.ops.object.mode_set(mode='EDIT')
    add_chain(data, (
        ("Root", None, (0., 0., 0.), (0., 0., .16)),
        ("Hips", "Root", HIPS, SPINE),
        ("Spine_01", "Hips", SPINE, CHEST),
        ("Spine_02", "Spine_01", CHEST, UPPER_CHEST),
        ("Spine_03", "Spine_02", UPPER_CHEST, NECK),
        ("Neck", "Spine_03", NECK, HEAD),
        ("Head", "Neck", HEAD, (0., -.052, 1.75)),
    ))
    for side, label, finger_suffix in ((1., "_L", ""), (-1., "_R", " 1")):
        clavicle, shoulder, elbow, hand, hip, knee, ankle, ball, toe = (
            n + label for n in ("Clavicle", "Shoulder", "Elbow", "Hand", "UpperLeg",
                               "LowerLeg", "Ankle", "Ball", "Toes"))
        elbow_joint = fit(ELBOW)
        wrist_joint = fit(WRIST)
        add_chain(data, (
            (clavicle, "Spine_03", CLAVICLE, SHOULDER),
            (shoulder, clavicle, SHOULDER, elbow_joint),
            (elbow, shoulder, elbow_joint, wrist_joint),
            (hand, elbow, wrist_joint, fit((.786, .059, 1.485))),
            (hip, "Hips", HIP, KNEE),
            (knee, hip, KNEE, ANKLE),
            (ankle, knee, ANKLE, BALL),
            (ball, ankle, BALL, TOE),
            (toe, ball, TOE, (.133, -.277, .024)),
        ), side)
        for name, points in FINGERS:
            points = [fit(point) for point in points]
            parent = hand
            for i, (start, end) in enumerate(zip(points, points[1:]), 1):
                bone = finger_name(name, i, finger_suffix)
                add_chain(data, ((bone, parent, start, end),), side)
                parent = bone
            if name in FINGER_TIPS:
                tip = finger_name(name, 4, finger_suffix)
                add_chain(data, ((tip, parent, points[-1], fit(FINGER_TIPS[name])),), side)
    bpy.ops.object.mode_set(mode='OBJECT')
    return rig


def smooth(low, high, value):
    t = max(0., min(1., (value - low) / (high - low)))
    return t * t * (3. - 2. * t)


def arm_scale(width, hand_scale):
    return 1. - (1. - hand_scale) * smooth(ARM_REFIT_START, ARM_REFIT_WRIST, width)


def extended_width(width, extra_arm_reach):
    # Split the extra reach at the elbow and translate the hand as one piece.
    upper_arm = smooth(ARM_REACH_START, ARM_REACH_ELBOW, width)
    forearm = smooth(ARM_REACH_ELBOW, ARM_REACH_CUFF, width)
    return width + .5 * extra_arm_reach * (upper_arm + forearm)


def invert_width(target, low, high, mapped_width):
    for _ in range(28):
        middle = (low + high) * .5
        if mapped_width(middle) < target:
            low = middle
        else:
            high = middle
    return (low + high) * .5


def width_before_arm_extension(width, extra_arm_reach):
    if extra_arm_reach == 0. or width <= ARM_REACH_START:
        return width
    if width >= ARM_REACH_CUFF + extra_arm_reach:
        return width - extra_arm_reach
    return invert_width(
        width, ARM_REACH_START, ARM_REACH_CUFF,
        lambda original: extended_width(original, extra_arm_reach),
    )


def refit_arm(point, hand_scale, extra_arm_reach=0.):
    scale = arm_scale(point[0], hand_scale)
    x, y, z = (anchor + (coordinate - anchor) * scale for coordinate, anchor in zip(point, ARM_REFIT_PIVOT))
    return extended_width(x, extra_arm_reach), y, z


def original_arm(point, hand_scale):
    """Evaluate the existing skin field at the point before the arm refit."""
    width, y, z = point
    if hand_scale == 1. or width <= ARM_REFIT_START:
        return point

    pivot_x, pivot_y, pivot_z = ARM_REFIT_PIVOT
    resized_wrist = pivot_x + (ARM_REFIT_WRIST - pivot_x) * hand_scale
    if width >= resized_wrist:
        original_width = pivot_x + (width - pivot_x) / hand_scale
    else:
        original_width = invert_width(
            width, ARM_REFIT_START, ARM_REFIT_WRIST,
            lambda original: pivot_x + (original - pivot_x) * arm_scale(original, hand_scale),
        )
    scale = arm_scale(original_width, hand_scale)
    return (original_width, pivot_y + (y - pivot_y) / scale, pivot_z + (z - pivot_z) / scale)


def chain_weights(names, transitions):
    weights = {}
    remaining = 1.
    for name, next_weight in zip(names, (*transitions, 0.)):
        weights[name] = remaining - next_weight
        remaining = next_weight
    return weights


def hand_weights(hand, suffix, x, y, z):
    if x < .71:
        return {hand: 1.}
    thumb = 1. - max(smooth(.020, .055, y), smooth(1.454, 1.478, z))
    middle = (1. - thumb) * smooth(.047, .071, y)
    index = 1. - thumb - middle
    weights = {hand: 1.}
    for (name, joints), amount in zip(FINGERS, (thumb, index, middle)):
        transitions = [smooth(joint[0] - .017, joint[0] + .017, x) for joint in joints[:3]]
        weights[hand] -= amount * transitions[0]
        names = (hand, *(finger_name(name, i, suffix) for i in range(1, 4)))
        for bone, weight in chain_weights(names, transitions).items():
            if bone != hand:
                weights[bone] = amount * weight
    return weights


def arm_weights(label, suffix, x, y, z):
    clavicle, shoulder, elbow, hand = (n + label for n in ("Clavicle", "Shoulder", "Elbow", "Hand"))
    shoulder_bend = smooth(SHOULDER[0] - .045, SHOULDER[0] + .075, x)
    elbow_bend = smooth(ELBOW[0] - .080, ELBOW[0] + .085, x)
    wrist_bend = smooth(WRIST[0] - .040, WRIST[0] + .028, x)
    weights = chain_weights((clavicle, shoulder, elbow, hand), (shoulder_bend, elbow_bend, wrist_bend))
    if wrist_bend:
        weights.update({bone: wrist_bend * weight for bone, weight in hand_weights(hand, suffix, x, y, z).items()})
    return weights


def leg_weights(label, x, y, z):
    upper_leg, lower_leg, ankle, ball = (n + label for n in ("UpperLeg", "LowerLeg", "Ankle", "Ball"))
    hip_bend = 1. - smooth(HIP[2] - .155, HIP[2] + .10, z)
    # Anchor the middle of the trouser seat as the two legs move independently.
    hip_bend *= 1. - smooth(.65, .75, z) * (1. - smooth(.008, .072, x))
    knee_bend = 1. - smooth(KNEE[2] - .090, KNEE[2] + .100, z)
    ankle_bend = 1. - smooth(ANKLE[2] - .030, ANKLE[2] + .065, z)
    # Toe-off across the barefoot ball joint. Keep high instep vertices in the foot.
    toe_bend = ankle_bend * (1. - smooth(BALL[1] - .042, BALL[1] + .039, y))
    return chain_weights(("Hips", upper_leg, lower_leg, ankle, ball), (hip_bend, knee_bend, ankle_bend, toe_bend))


def shoulder_blend_width(width, height):
    # Let the underside of the sleeve move with the arm sooner while the
    # outer shoulder stays supported by the torso. Fade out at both seams.
    upper = smooth(SHOULDER[2] - .100, SHOULDER[2] + .018, height)
    offset = .018 - .038 * upper
    span = smooth(.142, .193, width) * (1. - smooth(.237, .312, width))
    return width + offset * span


def skin_weights(point, follows_head, hand_scale=1., *, follows_neck=True, extra_arm_reach=0.):
    """Fit skin or an outfit to the Studio rest skeleton in metres."""
    x, y, z = point
    label = "_L" if x >= 0. else "_R"
    width = abs(x)
    if z < .96:
        return leg_weights(label, width, y, z)

    spine = smooth(SPINE[2] - .035, SPINE[2] + .095, z)
    chest = smooth(CHEST[2] - .040, CHEST[2] + .070, z)
    upper = smooth(UPPER_CHEST[2] - .050, UPPER_CHEST[2] + .059, z)
    # The scarf wraps the neck and shares the skin's neck field. The shirt
    # yoke, folded collar and lapels are sewn to the torso.
    neck_width = 1. - smooth(.058, .112, width)
    neck = neck_width * smooth(1.442, 1.536, z) if follows_neck else 0.
    head = 0.
    if follows_head:
        # Keep the chin and the underside of the jaw moving together. The
        # projection ends above the throat so yaw does not pull the chest up.
        jaw = .050 * (1. - smooth(-.117, -.009, y)) * smooth(1.499, 1.512, z)
        skull_width = max(neck_width, smooth(1.516, 1.548, z))
        head = skull_width * smooth(1.512 - jaw, 1.546 - jaw, z)
        neck = max(neck, head)
    torso = chain_weights(("Hips", "Spine_01", "Spine_02", "Spine_03", "Neck", "Head"),
                          (spine, chest, upper, neck, head))
    arm_width = width_before_arm_extension(width, extra_arm_reach)
    arm_width = shoulder_blend_width(arm_width, z)
    arm = smooth(.152, .279, arm_width)
    armpit = .105 * smooth(.17, .29, arm_width)
    arm *= smooth(1.319 - armpit, 1.441 - armpit, z)
    if not arm:
        return torso
    arm_bones = arm_weights(label, "" if x >= 0. else " 1", *original_arm((arm_width, y, z), hand_scale))
    return {**{bone: (1. - arm) * weight for bone, weight in torso.items()},
            **{bone: arm * weight for bone, weight in arm_bones.items()}}


def head_vertices(obj):
    mesh = obj.data
    if obj.name == FACE[1]:
        return {v.index for v in mesh.vertices}
    # Both detailed meshes contain a portion of the same skin surface. The
    # hair and cap remain above the collar in both levels of detail.
    vertices = {v.index for v in mesh.vertices if v.co.z >= HEAD[2] + .025}
    for polygon in mesh.polygons:
        if mesh.materials[polygon.material_index].name.startswith("Complexion -"):
            vertices.update(polygon.vertices)
    return vertices


def neckwear_vertices(obj):
    mesh = obj.data
    # The distant palette combines several fixed colours into one material.
    # Its proxy records the actual scarf vertices before consolidating slots.
    follows_neck = mesh.attributes.get(NECK_ATTRIBUTE)
    if follows_neck is not None:
        return {i for i, value in enumerate(follows_neck.data) if value.value}
    scarf = [tuple(face.vertices) for face in mesh.polygons
             if mesh.materials[face.material_index].name == "Madder-brown neckcloth"]
    return wrapped_scarf_vertices(scarf, lambda i: mesh.vertices[i].co.y > 0.)


def bind_mesh(obj, rig, hand_scale=1., extra_arm_reach=0.):
    # Keep folding edges and cuffs in the same deformation field as the geometry
    # they overlap. The two LODs share the field to avoid silhouette pops.
    groups = {}
    moving_head = head_vertices(obj)
    moving_neck = moving_head | neckwear_vertices(obj)
    for vertex in obj.data.vertices:
        weights = skin_weights(
            vertex.co, vertex.index in moving_head, hand_scale, follows_neck=vertex.index in moving_neck,
            extra_arm_reach=extra_arm_reach,
        )
        strongest = sorted(((bone, w) for bone, w in weights.items() if w > .0001),
                           key=lambda item: -item[1])[:4]
        total = sum(weight for _, weight in strongest)
        for bone, weight in strongest:
            if bone not in groups:
                groups[bone] = obj.vertex_groups.new(name=PREFIX + bone)
            groups[bone].add((vertex.index,), weight / total, 'REPLACE')
    obj.parent = rig
    modifier = obj.modifiers.new("Studio Skeleton", 'ARMATURE')
    modifier.object = rig


def clean_head_seam(obj):
    """Remove internal mirror caps and triangulate before Unity imports the skin."""
    mesh = obj.data
    surface = bmesh.new()
    try:
        surface.from_mesh(mesh)
        mirror_caps = [face for face in surface.faces
                       if mesh.materials[face.material_index].name == "Complexion - warm ochre"
                       and all(abs(v.co.x) < 1e-6 and v.co.z > 1.43 for v in face.verts)]
        bmesh.ops.delete(surface, geom=mirror_caps, context='FACES_ONLY')
        bmesh.ops.triangulate(surface, faces=list(surface.faces), quad_method='BEAUTY')
        surface.to_mesh(mesh)
    finally:
        surface.free()
    mesh.update()


def srgb_byte(linear):
    srgb = 12.92 * linear if linear < .0031308 else 1.055 * linear ** (1. / 2.4) - .055
    return round(max(0., min(1., srgb)) * 255.)


def write_palette(path, colours, width):
    def chunk(kind, contents):
        crc = zlib.crc32(kind + contents)
        return struct.pack(">I", len(contents)) + kind + contents + struct.pack(">I", crc)

    rows = bytes(component for colour in colours for component in colour)
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, 1, 8, 2, 0, 0, 0))
        + chunk(b"sRGB", b"\x00")
        + chunk(b"IDAT", zlib.compress(b"\x00" + rows + bytes(3 * (width - len(colours)))))
        + chunk(b"IEND", b"")
    )


def bake_far_palette(objects, path):
    def fixed_loops(obj):
        mesh = obj.data
        for polygon in mesh.polygons:
            if mesh.materials[polygon.material_index].name == FIXED:
                yield from polygon.loop_indices

    def colour_loop(obj, indices):
        attribute = obj.data.color_attributes[COLOUR_LAYER]
        for index in indices:
            yield index, tuple(srgb_byte(v) for v in attribute.data[index].color[:3])

    colours = sorted({colour for obj in objects for _, colour in colour_loop(obj, fixed_loops(obj))})
    width = 1 << (len(colours) - 1).bit_length()
    positions = {colour: (i + .5) / width for i, colour in enumerate(colours)}
    for obj in objects:
        uvs = obj.data.uv_layers.new(name="Far palette").uv
        for index, colour in colour_loop(obj, fixed_loops(obj)):
            uvs[index].vector = (positions[colour], .5)
    write_palette(path, colours, width)


def write_materials(objects, path):
    materials = dict.fromkeys(
        material for obj in sorted(objects, key=lambda obj: obj.name) for material in obj.data.materials
    )
    definitions = []
    for material in materials:
        bsdf = next(node for node in material.node_tree.nodes if node.type == 'BSDF_PRINCIPLED')
        base = bsdf.inputs["Base Color"]
        definitions.append({
            "name": material.name,
            "color": list(material.diffuse_color if base.is_linked else base.default_value),
            "roughness": bsdf.inputs["Roughness"].default_value,
            "metallic": bsdf.inputs["Metallic"].default_value,
        })
    path.write_text(json.dumps({"materials": definitions}, indent=2) + "\n", encoding="utf-8")


def export(output):
    root = bpy.data.collections["Sailor"].objects["Sailor • character"]
    hand_scale = float(root.get("Studio hand scale", 1.))
    if not 0. < hand_scale <= 1.:
        raise ValueError(f"Studio hand scale must be in (0, 1], found {hand_scale}")
    extra_arm_reach = float(root.get("Studio extra arm reach", 0.)) * ARM_SOURCE_SCALE
    if not 0. <= extra_arm_reach < float("inf"):
        raise ValueError(f"Studio extra arm reach must be finite and non-negative, found {extra_arm_reach}")
    # End the hidden distant shin just inside the hem so it cannot poke through
    # the simplified trousers when the animated knee bends.
    scene = prepare_model(distant_foot_height=.215)
    for vertex in scene.objects["Distant body"].data.vertices:
        vertex.co.z = max(0., vertex.co.z)
    scene.unit_settings.system = 'METRIC'
    objects = [scene.objects[name] for name in (*BODY, *FACE)]
    for obj in objects:
        if obj.name in (BODY[0], FACE[0]):
            clean_head_seam(obj)
        obj.data.validate(clean_customdata=False)
        if obj.name in FACE:
            keys = tuple(key.name for key in obj.data.shape_keys.key_blocks[1:])
            if keys != FACE_NAMES:
                raise ValueError(f"{obj.name}: expected {FACE_NAMES}, found {keys}")
    bake_far_palette([obj for obj in objects if obj.name.startswith("Distant")],
                     output.with_name(f"{output.stem}FarPalette.png"))
    write_materials(objects, output.with_name(f"{output.stem}Materials.json"))

    rig = make_armature(scene, hand_scale, extra_arm_reach)
    for obj in objects:
        bind_mesh(obj, rig, hand_scale, extra_arm_reach)

    # Bind the separate pieces first so the jaw and collar keep their own weights.
    # Export one skinned renderer per LOD so Unity draws the face with the sailor.
    for body_name, face_name in zip(BODY, FACE):
        body, face = scene.objects[body_name], scene.objects[face_name]
        bpy.ops.object.select_all(action='DESELECT')
        body.select_set(True)
        face.select_set(True)
        bpy.context.view_layer.objects.active = body
        bpy.ops.object.join()
        if tuple(key.name for key in body.data.shape_keys.key_blocks[1:]) != FACE_NAMES:
            raise ValueError(f"{body_name} lost its face presets during the join")

    rig.select_set(True)
    for name in BODY:
        scene.objects[name].select_set(True)
    settings = bpy.ops.export_scene.fbx(
        filepath=str(output), use_selection=True, object_types={'MESH', 'ARMATURE'},
        axis_forward='-Z', axis_up='Y', apply_scale_options='FBX_SCALE_UNITS',
        mesh_smooth_type='FACE', use_mesh_modifiers=False, colors_type='LINEAR',
        add_leaf_bones=False, bake_anim=False,
    )
    if settings != {'FINISHED'}:
        raise RuntimeError(f"Blender FBX export returned {settings}")


if __name__ == "__main__":
    args = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    if len(args) != 1 or Path(args[0]).suffix.lower() != ".fbx":
        raise SystemExit("Supply one destination ending in .fbx after --")
    export(Path(args[0]).resolve())

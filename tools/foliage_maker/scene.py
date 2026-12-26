"""Blender's side: pictures, mesh objects, the game-like light, glb export, renders."""

from math import radians, tan

import bpy
import numpy as np
from mathutils import Vector

import textures as tx

# The art guide's light, multipliers in linear light.
SUN = (1.15, 0.95, 0.55)
SHADE = (0.55, 0.62, 0.80)
SUN_DIR = Vector((-0.55, -0.66, 0.51)).normalized()
SKY = "9ec4f0"
GROUND = ("28451b", "467226", "7fad41")
# A tree's own tint, which the game keeps per instance. Not part of the glb.
TINTS = {"spruce": [(1.0, 1.0, 1.0), (1.15, 1.08, 0.9), (0.9, 0.98, 1.1), (1.06, 1.1, 0.95)],
         "spire": [(0.85, 0.98, 1.2), (1.0, 1.0, 1.0), (0.82, 0.92, 1.05), (0.95, 1.08, 1.15)],
         "pine": [(1.3, 1.15, 0.8), (1.1, 1.1, 1.0), (1.45, 1.22, 0.75), (1.0, 1.05, 1.1)]}


def linear(hexa):
    c = [int(hexa[i:i + 2], 16) / 255 for i in (0, 2, 4)]
    return [v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in c]


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def save_png(path, rgba):
    """`rgba` is uint8 with row 0 at the top."""
    h, w, _ = rgba.shape
    img = bpy.data.images.new("tmp", w, h, alpha=True)
    img.pixels.foreach_set((rgba[::-1].astype(np.float32) / 255).ravel())
    img.filepath_raw, img.file_format = str(path), "PNG"
    img.save()
    bpy.data.images.remove(img)


def read_png(path):
    img = bpy.data.images.load(str(path))
    w, h = img.size
    buf = np.empty(w * h * 4, np.float32)
    img.pixels.foreach_get(buf)
    bpy.data.images.remove(img)
    return np.round(buf.reshape(h, w, 4)[::-1] * 255).astype(np.uint8)


class _Nodes:
    def __init__(self, mat):
        mat.use_nodes = True
        self.nodes, self.links = mat.node_tree.nodes, mat.node_tree.links
        self.nodes.clear()

    def new(self, kind, **props):
        n = self.nodes.new(kind)
        for key, value in props.items():
            setattr(n, key, value)
        return n

    def math(self, operation, *values, vector=True):
        n = self.new("ShaderNodeVectorMath" if vector else "ShaderNodeMath", operation=operation)
        for socket, value in zip(n.inputs, values):
            if isinstance(value, bpy.types.NodeSocket):
                self.links.new(value, socket)
            else:
                socket.default_value = value
        return n.outputs["Value"] if operation == "DOT_PRODUCT" else n.outputs[0]

    def attribute(self, name, output="Color"):
        return self.new("ShaderNodeAttribute", attribute_name=name).outputs[output]


def material(name, path, layer, tint=(1, 1, 1)):
    """texture x occlusion x (blue shade + warm sun), on the stored normal, both faces."""
    mat = bpy.data.materials.new(name)
    mat.use_backface_culling = False
    t = _Nodes(mat)
    tex = t.new("ShaderNodeTexImage", interpolation="Closest",
                extension="REPEAT" if layer >= tx.BARK else "EXTEND")  # 2 up: wood
    tex.image = bpy.data.images.load(str(path), check_existing=True)
    turn = t.new("ShaderNodeVectorTransform", vector_type="NORMAL", convert_from="OBJECT",
                 convert_to="WORLD")
    t.links.new(t.attribute("nrm", "Vector"), turn.inputs[0])
    facing = t.math("DOT_PRODUCT", turn.outputs[0], SUN_DIR)
    if layer < tx.BARK:  # leaves take the sun softly round their sides
        facing = t.math("MULTIPLY_ADD", facing, 0.85, 0.15, vector=False)
    facing = t.math("MAXIMUM", facing, 0.0, vector=False)
    sun = t.new("ShaderNodeVectorMath", operation="SCALE")
    sun.inputs[0].default_value = SUN
    t.links.new(facing, sun.inputs["Scale"])
    light = t.math("ADD", sun.outputs[0], SHADE)
    colour = t.math("MULTIPLY", tex.outputs["Color"], light)
    colour = t.math("MULTIPLY", colour, t.attribute("Col"))
    colour = t.math("MULTIPLY", colour, tint)
    emit = t.new("ShaderNodeEmission")
    t.links.new(colour, emit.inputs["Color"])
    out = t.new("ShaderNodeOutputMaterial")
    if layer >= tx.BARK:
        t.links.new(emit.outputs[0], out.inputs["Surface"])
        return mat
    clip = t.math("GREATER_THAN", tex.outputs["Alpha"], 0.5, vector=False)
    hole = t.new("ShaderNodeBsdfTransparent")
    mix = t.new("ShaderNodeMixShader")
    t.links.new(clip, mix.inputs[0])
    t.links.new(hole.outputs[0], mix.inputs[1])
    t.links.new(emit.outputs[0], mix.inputs[2])
    t.links.new(mix.outputs[0], out.inputs["Surface"])
    return mat


def tree(name, mesh, textures, tint):
    """A Blender object: UV0 picture, UV1 (layer, sway), colour = occlusion."""
    data = bpy.data.meshes.new(name)
    data.from_pydata(mesh.co, [], mesh.tris)
    loops = [v for tri in mesh.tris for v in tri]
    uv = data.uv_layers.new(name="UVMap")
    uv.data.foreach_set("uv", [c for v in loops for c in mesh.uv[v]])
    extra = data.uv_layers.new(name="layer_sway")
    # glTF flips v, so 1 - sway here comes out as sway in the file.
    extra.data.foreach_set("uv", [c for v in loops for c in (mesh.layer[v], 1 - mesh.sway[v])])
    col = data.color_attributes.new("Col", "FLOAT_COLOR", "POINT")
    col.data.foreach_set("color", [c for a in mesh.ao for c in (a, a, a, 1.0)])
    data.color_attributes.active_color = col
    nrm = data.attributes.new("nrm", "FLOAT_VECTOR", "POINT")
    nrm.data.foreach_set("vector", [c for n in mesh.normal for c in n])
    data.polygons.foreach_set("use_smooth", [True] * len(data.polygons))
    data.normals_split_custom_set_from_vertices(mesh.normal)
    for layer, path in enumerate(textures):
        data.materials.append(material(f"{name}_{layer}", path, layer,
                                       tint if layer < tx.BARK else (1, 1, 1)))
    data.polygons.foreach_set("material_index", [mesh.layer[tri[0]] for tri in mesh.tris])
    obj = bpy.data.objects.new(name, data)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def export_glb(obj, path):
    """One primitive, geometry only: the game brings its own material."""
    obj.data.materials.clear()
    obj.data.attributes.remove(obj.data.attributes["nrm"])
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.export_scene.gltf(
        filepath=str(path), export_format="GLB", use_selection=True, export_yup=True,
        export_normals=True, export_texcoords=True, export_materials="NONE",
        export_vertex_color="ACTIVE", export_active_vertex_color_when_no_material=True,
        export_attributes=False)


def ground(reach=900.0):
    """The guide's green in the flat-ground light, fading into the sky far off."""
    size = 256
    rng = np.random.default_rng(3)
    pick = np.repeat(np.repeat(rng.random((size // 2, size // 2)), 2, 0), 2, 1)
    cols = [[int(h[i:i + 2], 16) for i in (0, 2, 4)] + [255] for h in GROUND]
    img = np.zeros((size, size, 4), np.uint8)
    img[:] = cols[1]
    img[pick < 0.12] = cols[0]
    img[pick > 0.95] = cols[2]
    tile = bpy.data.images.new("ground", size, size, alpha=True)
    tile.pixels.foreach_set((img.astype(np.float32) / 255).ravel())

    data = bpy.data.meshes.new("ground")
    r = reach
    data.from_pydata([(-r, -r, 0), (r, -r, 0), (r, r, 0), (-r, r, 0)], [], [(0, 1, 2, 3)])
    mat = bpy.data.materials.new("ground")
    t = _Nodes(mat)
    geo = t.new("ShaderNodeNewGeometry")
    tex = t.new("ShaderNodeTexImage", interpolation="Linear")
    tex.image = tile
    t.links.new(t.math("MULTIPLY", geo.outputs["Position"], (1 / 16,) * 3), tex.inputs["Vector"])
    light = [sh + su * SUN_DIR.z for sh, su in zip(SHADE, SUN)]
    colour = t.math("MULTIPLY", tex.outputs["Color"], light)
    dist = t.new("ShaderNodeCameraData").outputs["View Distance"]
    far = t.new("ShaderNodeMapRange")
    far.inputs["From Min"].default_value, far.inputs["From Max"].default_value = 70, 600
    t.links.new(dist, far.inputs["Value"])
    mix = t.new("ShaderNodeMix", data_type="RGBA")
    t.links.new(far.outputs[0], mix.inputs["Factor"])
    t.links.new(colour, mix.inputs["A"])
    mix.inputs["B"].default_value = (*linear(SKY), 1)
    emit = t.new("ShaderNodeEmission")
    t.links.new(mix.outputs["Result"], emit.inputs["Color"])
    out = t.new("ShaderNodeOutputMaterial")
    t.links.new(emit.outputs[0], out.inputs["Surface"])
    data.materials.append(mat)
    bpy.context.scene.collection.objects.link(bpy.data.objects.new("ground", data))


def label(text, location, size):
    curve = bpy.data.curves.new("label", "FONT")
    curve.body, curve.size, curve.align_x = text, size, "CENTER"
    mat = bpy.data.materials.new("ink")
    t = _Nodes(mat)
    emit = t.new("ShaderNodeEmission")
    emit.inputs["Color"].default_value = (*linear("101820"), 1)
    out = t.new("ShaderNodeOutputMaterial")
    t.links.new(emit.outputs[0], out.inputs["Surface"])
    curve.materials.append(mat)
    obj = bpy.data.objects.new("label", curve)
    obj.location, obj.rotation_euler = location, (radians(90), 0, 0)
    bpy.context.scene.collection.objects.link(obj)


def render(path, size, look_at, width, pitch=5.0, lens=85.0):
    """A camera in front (-Y), `width` units across at the looked-at point."""
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_EEVEE"
    scene.eevee.taa_render_samples = 16
    scene.render.filter_size = 1.0
    scene.render.dither_intensity = 0.0
    scene.view_settings.view_transform = "Standard"
    scene.render.resolution_x, scene.render.resolution_y = size
    scene.render.image_settings.file_format = "PNG"
    world = bpy.data.worlds.new("sky")
    scene.world = world
    world.use_nodes = True
    back = world.node_tree.nodes["Background"]
    back.inputs["Color"].default_value = (*linear(SKY), 1)
    back.inputs["Strength"].default_value = 1.0
    cam = bpy.data.cameras.new("cam")
    cam.lens, cam.sensor_fit, cam.clip_end = lens, "HORIZONTAL", 3000
    distance = width * lens / cam.sensor_width
    obj = bpy.data.objects.new("cam", cam)
    scene.collection.objects.link(obj)
    obj.location = Vector(look_at) + Vector((0, -distance, distance * tan(radians(pitch))))
    obj.rotation_euler = (radians(90 - pitch), 0, 0)
    scene.camera = obj
    scene.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)

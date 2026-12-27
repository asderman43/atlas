"""scene.py's object builder for opaque layers: every picture repeats, no cut-outs, full sun."""

import bpy

import scene


def _material(name, path):
    mat = bpy.data.materials.new(name)
    mat.use_backface_culling = False
    t = scene._Nodes(mat)
    tex = t.new("ShaderNodeTexImage", interpolation="Closest", extension="REPEAT")
    tex.image = bpy.data.images.load(str(path), check_existing=True)
    turn = t.new("ShaderNodeVectorTransform", vector_type="NORMAL", convert_from="OBJECT",
                 convert_to="WORLD")
    t.links.new(t.attribute("nrm", "Vector"), turn.inputs[0])
    facing = t.math("DOT_PRODUCT", turn.outputs[0], scene.SUN_DIR)
    facing = t.math("MAXIMUM", facing, 0.0, vector=False)
    sun = t.new("ShaderNodeVectorMath", operation="SCALE")
    sun.inputs[0].default_value = scene.SUN
    t.links.new(facing, sun.inputs["Scale"])
    light = t.math("ADD", sun.outputs[0], scene.SHADE)
    colour = t.math("MULTIPLY", tex.outputs["Color"], light)
    colour = t.math("MULTIPLY", colour, t.attribute("Col"))
    emit = t.new("ShaderNodeEmission")
    t.links.new(colour, emit.inputs["Color"])
    out = t.new("ShaderNodeOutputMaterial")
    t.links.new(emit.outputs[0], out.inputs["Surface"])
    return mat


def shape(name, mesh, paths):
    """As scene.tree; `paths` maps a layer number to its picture."""
    data = bpy.data.meshes.new(name)
    data.from_pydata(mesh.co, [], mesh.tris)
    loops = [v for tri in mesh.tris for v in tri]
    uv = data.uv_layers.new(name="UVMap")
    uv.data.foreach_set("uv", [c for v in loops for c in mesh.uv[v]])
    extra = data.uv_layers.new(name="layer_sway")
    extra.data.foreach_set("uv", [c for v in loops for c in (mesh.layer[v], 1 - mesh.sway[v])])
    col = data.color_attributes.new("Col", "FLOAT_COLOR", "POINT")
    col.data.foreach_set("color", [c for a in mesh.ao for c in (a, a, a, 1.0)])
    data.color_attributes.active_color = col
    nrm = data.attributes.new("nrm", "FLOAT_VECTOR", "POINT")
    nrm.data.foreach_set("vector", [c for n in mesh.normal for c in n])
    data.polygons.foreach_set("use_smooth", [True] * len(data.polygons))
    data.normals_split_custom_set_from_vertices(mesh.normal)
    layers = sorted(set(mesh.layer))
    for layer in layers:
        data.materials.append(_material(f"{name}_{layer}", paths[layer]))
    data.polygons.foreach_set("material_index", [layers.index(mesh.layer[tri[0]]) for tri in mesh.tris])
    obj = bpy.data.objects.new(name, data)
    bpy.context.scene.collection.objects.link(obj)
    return obj

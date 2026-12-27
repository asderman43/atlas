// Experiment (branch experiment/ps2-look): the night torch and the muted grade.
// Bevy's in-shader tone mapping does only exposure and post saturation of
// `ColorGrading`, so the grade is written out here; `render/look.rs` has the
// same for the clear colour.

#import bevy_pbr::mesh_view_bindings::view

// Linear colour times the night's ambient and a torch held at the camera.
fn look_torch(colour: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    let ambient = vec3(0.07, 0.08, 0.2);
    let torch = vec3(1.0, 0.43, 0.12);
    let d = world - view.world_position;
    let fall = max(1.0 - dot(d, d) / (18.0 * 18.0), 0.0);
    return colour * (ambient + torch * 3.2 * fall * fall);
}

// Muted and a little olive: less saturation, warm highlights, lifted blue shadows.
fn look_grade(c0: vec3<f32>) -> vec3<f32> {
    let l = dot(c0, vec3(0.2126, 0.7152, 0.0722));
    var c = mix(vec3(l), c0, 0.68);
    c *= mix(vec3(0.94, 0.98, 1.0), vec3(1.08, 1.0, 0.82), smoothstep(0.03, 0.4, l));
    c = pow(max(c, vec3(0.0)), vec3(1.12)) * 0.92;
    return c + vec3(0.0024, 0.0032, 0.0056);
}

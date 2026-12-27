//! Drawing the terrain: its material, its textures (files, `sources.rs`; made
//! into an array, `array.rs`) and climate map.

pub mod array;
mod bc7;
pub mod broad;
pub mod climate;
pub mod material;
pub mod sources;
pub mod textures;

#[cfg(test)]
mod tests {
    /// Numbers `terrain.wesl` repeats are those of the code that makes its maps.
    #[test]
    fn the_shader_has_the_maps_numbers() {
        let shader = include_str!("../../../assets/shaders/terrain/terrain.wesl");
        for (name, value) in [("BROAD_UNITS", super::broad::UNITS), ("TINT_MAX", super::climate::TINT_MAX)] {
            let line = format!("const {name}: f32 = {value:?};");
            assert!(shader.contains(&line), "terrain.wesl should say {line}");
        }
        let shader = include_str!("../../../assets/shaders/daylight.wesl");
        let [x, y, z] = atlas_world::sun::SUN_DIR.to_array();
        let line = format!("const SUN_DIR: vec3<f32> = vec3({x:?}, {y:?}, {z:?});");
        assert!(shader.contains(&line), "daylight.wesl should say {line}");
    }
}

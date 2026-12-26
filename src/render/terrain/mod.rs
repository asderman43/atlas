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
    /// Numbers `terrain.wgsl` repeats are those of the code that makes its maps.
    #[test]
    fn the_shader_has_the_maps_numbers() {
        let shader = include_str!("../../../assets/shaders/terrain/terrain.wgsl");
        for (name, value) in [("BROAD_UNITS", super::broad::UNITS), ("TINT_MAX", super::climate::TINT_MAX)] {
            let line = format!("const {name}: f32 = {value:?};");
            assert!(shader.contains(&line), "terrain.wgsl should say {line}");
        }
    }
}

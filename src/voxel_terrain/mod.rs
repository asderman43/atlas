pub mod animals;
pub mod config;
pub mod isosurface;
pub mod demo;
pub mod camera;
pub mod render;
pub mod stream;
pub mod water;
pub mod world;

// Re-export utils so submodules can use `super::util`.
mod utils {
    pub mod util;
}
pub use utils::util;

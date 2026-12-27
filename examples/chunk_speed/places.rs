//! Places of every kind the generator makes, found by asking it.

use atlas_world::{generator::{Shape, WorldGen}, lod::NodeKey};
use bevy::math::{IVec2, IVec3};

pub struct Place {
    pub name: &'static str,
    pub at: IVec2,
}

/// The first place of each kind, on a grid gone through in one order: the same ones as long as
/// the world is the same.
pub fn find(gen: &WorldGen) -> Vec<Place> {
    type Kind = (&'static str, fn(&Shape) -> bool);
    let kinds: [Kind; 13] = [
        ("lowland", |s| s.deep == 1.0 && s.height < 10.0),
        ("hills", |s| s.deep == 1.0 && s.height > 30.0 && s.height < 60.0 && s.rock < 0.1),
        ("mountain", |s| s.height > 250.0 && s.rock > 0.9),
        ("peak", |s| s.height > 480.0),
        ("meadow", |s| s.height > 170.0 && s.height < 230.0 && s.rock < 0.1),
        ("terraces", |s| s.deep == 1.0 && s.rock > 0.9 && s.height < 110.0),
        ("desert", |s| s.biome.desert > 0.9),
        ("savanna", |s| s.biome.savanna > 0.9),
        ("tundra", |s| s.biome.tundra > 0.9),
        ("lush forest", |s| s.biome.lush > 0.9 && s.height < 80.0),
        ("autumn", |s| s.biome.autumn > 0.9 && s.height < 80.0),
        ("cave mouths", |s| s.deep == 1.0 && s.entrance > 0.95),
        ("ravine", |s| s.deep == 1.0 && s.ravine.y > 5.0 && s.ravine.x < 1.0),
    ];
    let mut out = vec![Place { name: "start", at: IVec2::new(130, 130) }, Place { name: "start's caves", at: IVec2::new(40, 60) }];
    for (name, is) in kinds {
        // Rings of a square, growing: 97 apart, out to 12 km.
        let found = (4..125i32).flat_map(|r| (-r..=r).flat_map(move |a| [IVec2::new(a, -r), IVec2::new(r, a), IVec2::new(-a, r), IVec2::new(-r, -a)])).map(|c| c * 97 + 11).find(|p| is(&gen.shape(p.x as f32, p.y as f32)));
        match found {
            Some(at) => out.push(Place { name, at }),
            None => println!("no {name} found"),
        }
    }
    let names: Vec<String> = out.iter().map(|p| format!("{} {}", p.name, p.at)).collect();
    println!("places: {}", names.join(", "));
    out
}

/// The node of `level` that holds a place's ground.
pub fn over(gen: &WorldGen, place: &Place, level: u8) -> NodeKey {
    let y = gen.shape(place.at.x as f32, place.at.y as f32).height as i32;
    NodeKey::at(IVec3::new(place.at.x, y, place.at.y).as_vec3(), level)
}

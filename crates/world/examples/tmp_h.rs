use std::time::Instant; use atlas_world::{generator::WorldGen,land::*,lod::*,noise::*}; use bevy_math::prelude::*;
fn best(mut f:impl FnMut())->f64{ (0..15).map(|_|{let t=Instant::now(); f(); t.elapsed().as_nanos() as f64/1e3}).fold(f64::MAX,f64::min)}
fn main(){ let gen=WorldGen::default();
 for level in 0..7 { let mut a=[0.0;4]; let ps=[(130.,130.),(399.,-377.),(1078.,1951.),(3891.,2824.),(-1929.,3988.),(-1347.,1272.),(1563.,1563.),(-377.,-1444.)];
  for (x,z) in ps { let f=Footprint::node(NodeKey::holding(IVec3::new(x as i32,30,z as i32),level));
   let at=LandShadow::asks(f); let mut o=Vec::with_capacity(at.len()+8);
   a[0]+=at.len() as f64/8.; a[1]+=best(||{o.clear(); gen.heights_at(&at,&mut o)})/8.; a[2]+=best(||{std::hint::black_box(LandShadow::asks(f));})/8.; a[3]+=best(||{std::hint::black_box(LandShadow::new(&gen,f,None));})/8.; }
  println!("L{level}: columns {:.0}, heights {:.0} us ({:.0} ns each), all but them {:.0} us, whole {:.0} us",a[0],a[1],a[1]*1e3/a[0],a[2],a[3]); }
}

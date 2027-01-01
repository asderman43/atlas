//! What to build first, and when an old node goes: the stream's decisions that need nothing
//! but nodes.

use bevy::{
    platform::collections::{HashMap, HashSet},
    prelude::*,
};

use atlas_world::{generator::WorldGen, lod::{swap, NodeKey}, nest::Nest};

/// Whether a node lies under the generated ground, by the ground at 25 places over it. (Wrong
/// for a pit between them: then it is made once a line gets there.)
pub(super) fn is_buried(key: NodeKey, gen: &WorldGen) -> bool {
    let (from, quarter) = (key.min().as_vec3(), key.size() as f32 / 4.0);
    let at: [Vec2; 25] = std::array::from_fn(|i| from.xz() + Vec2::new((i % 5) as f32, (i / 5) as f32) * quarter);
    gen.shapes_at(&at).iter().all(|s| s.height > key.max().y as f32 + 4.0)
}

/// `todo` in the order to build it: by `rank` (lowest first; whether an old node is drawn in
/// its place), then the `urgent`, then the nearest; the rock row below the surface last, by
/// when its footprints' bounds are cached (it is mostly known solid).
///
/// The nodes in the place of an old one of `old` go one after another: it goes only when all of
/// them are there. So they are ranked and measured as the old one, not each by itself, and none
/// is urgent: there is no gap.
pub(super) fn build_order(todo: Vec<NodeKey>, old: &Nest, urgent: &HashSet<NodeKey>, eye: Vec3, rank: impl Fn(NodeKey, bool) -> u8) -> Vec<NodeKey> {
    let mut order: Vec<_> = todo
        .into_iter()
        .map(|k| {
            let instead = old.meets(k);
            let whole = old.around(k).next().unwrap_or(k);
            let first = (rank(whole, instead), instead || !urgent.contains(&k), k.index.y < 0 && !instead);
            (first, whole.distance(eye), whole.index.to_array(), k.distance(eye), k)
        })
        .collect();
    order.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)).then(a.3.total_cmp(&b.3)).then(a.4.index.y.cmp(&b.4.index.y)));
    order.into_iter().map(|o| o.4).collect()
}

/// [`swap`], but an old node that is `drawn` also stays while a wanted stand-in in its place is
/// `rising`: a line got to it, and what is to be seen there is still being built. One that
/// draws nothing doesn't wait: it would only keep hidden what is ready beside the stand-in.
pub(super) fn swap_risen<R>(
    wanted: &HashSet<NodeKey>,
    resident: &HashMap<NodeKey, R>,
    drawn: impl Fn(&NodeKey) -> bool,
    rising: impl Fn(&NodeKey) -> bool,
) -> (Vec<NodeKey>, Vec<(NodeKey, bool)>) {
    let (mut retire, mut shown) = swap(wanted, resident);
    if retire.is_empty() {
        return (retire, shown);
    }
    let rising: Nest = wanted.iter().filter(|k| rising(k)).copied().collect();
    let mut staying = Vec::new();
    retire.retain(|o| {
        let stays = rising.meets(*o) && drawn(o);
        if stays {
            staying.push(*o);
        }
        !stays
    });
    let staying: Nest = staying.into_iter().collect();
    for (key, show) in &mut shown {
        *show &= !staying.meets(*key);
    }
    (retire, shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: NodeKey = NodeKey { level: 1, index: IVec3::new(4, 0, 4) };

    fn set(keys: &[NodeKey]) -> HashSet<NodeKey> {
        keys.iter().copied().collect()
    }

    fn nest(keys: &[NodeKey]) -> Nest {
        keys.iter().copied().collect()
    }

    fn all(keys: &[NodeKey]) -> HashMap<NodeKey, ()> {
        keys.iter().map(|k| (*k, ())).collect()
    }

    #[test]
    fn what_lies_under_the_ground_is_buried() {
        let gen = WorldGen::default();
        let ground = gen.shape(150.0, 120.0).height;
        let at = |y: f32| NodeKey::holding(Vec3::new(150.0, y, 120.0).floor().as_ivec3(), 0);
        assert!(is_buried(at(ground - 200.0), &gen));
        assert!(!is_buried(at(ground), &gen), "the ground runs through it");
        assert!(!is_buried(at(ground + 200.0), &gen));
    }

    /// A split node's parts, half of them out of view, aren't parted by a node farther off.
    #[test]
    fn the_parts_of_a_split_node_go_one_after_another() {
        let kids = OLD.children();
        let far = NodeKey { level: 1, index: IVec3::new(9, 0, 4) };
        let mut todo = far.children().to_vec();
        todo.extend(kids);
        // In view: the old nodes as wholes, but of the parts only every other one.
        let in_view = |k: NodeKey| k == OLD || k == far || k.index.x % 2 == 0;
        let rank = |k: NodeKey, instead: bool| match (in_view(k), instead) {
            (true, false) => 0,
            (true, true) => 1,
            (false, false) => 2,
            (false, true) => 3,
        };
        let eye = OLD.min().as_vec3();
        let order = build_order(todo.clone(), &nest(&[OLD, far]), &HashSet::default(), eye, rank);
        assert_eq!(set(&order[..8]), set(&kids));
        assert_eq!(build_order(todo.clone(), &nest(&[OLD, far]), &set(&far.children()[..1]), eye, rank), order, "no gap, so not urgent");
        // Where nothing is there comes before both.
        let gap = NodeKey { level: 1, index: IVec3::new(20, 0, 4) };
        todo.push(gap);
        assert_eq!(build_order(todo, &nest(&[OLD, far]), &HashSet::default(), eye, rank)[0], gap);
    }

    #[test]
    fn an_old_node_drawn_waits_for_what_rises_in_its_place() {
        let kids = OLD.children();
        let (wanted, mut there) = (set(&kids), all(&kids));
        there.insert(OLD, ());
        let (retire, shown) = swap_risen(&wanted, &there, |_| true, |k| *k == kids[3]);
        assert!(retire.is_empty() && shown.iter().all(|s| !s.1), "{retire:?} {shown:?}");
        let (retire, shown) = swap_risen(&wanted, &there, |_| true, |_| false);
        assert!(retire == [OLD] && shown.len() == 8 && shown.iter().all(|s| s.1), "{retire:?} {shown:?}");
    }

    /// One that draws nothing would keep a hole where the ready ones could be.
    #[test]
    fn an_old_node_that_draws_nothing_waits_for_nothing() {
        let kids = OLD.children();
        let mut there = all(&kids);
        there.insert(OLD, ());
        let (retire, shown) = swap_risen(&set(&kids), &there, |_| false, |k| *k == kids[3]);
        assert!(retire == [OLD] && shown.iter().all(|s| s.1), "{retire:?} {shown:?}");
    }

    /// An old stand-in that was to be built when it stopped being wanted goes like any other:
    /// once it stayed for good, and the world never came to rest.
    #[test]
    fn an_old_stand_in_still_rising_goes() {
        let kids = OLD.children();
        // Split, and the other way round: a finer one whose place a coarser one takes.
        for (old, new) in [(vec![OLD], kids.to_vec()), (kids.to_vec(), vec![OLD])] {
            let mut there = all(&new);
            there.extend(old.iter().map(|k| (*k, ())));
            for drawn in [false, true] {
                let (retire, shown) = swap_risen(&set(&new), &there, |_| drawn, |k| old.contains(k));
                assert_eq!(set(&retire), set(&old));
                assert!(shown.iter().all(|s| s.1));
            }
        }
    }
}

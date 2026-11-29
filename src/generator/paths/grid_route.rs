//! Cheapest route over a set of grid cells: Dijkstra from several start cells
//! to one target, 4-connected, each cell entered costing what the caller says.
//! For small areas (a garden path, a yard); roads use [`super::routing`].

use crate::geometry::{Point2D, CARDINALS_2D};
use crate::util::{HashMap, HashSet};

/// Cheapest 4-connected route over `walk` from any of `from` to `to`, each
/// cell entered costing `cost(cell)`. `None` when `to` can't be reached.
pub fn cheapest_route(from: &[Point2D], to: Point2D, walk: &HashSet<Point2D>, cost: &dyn Fn(Point2D) -> u32) -> Option<Vec<Point2D>> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    let mut best: HashMap<Point2D, u32> = HashMap::default();
    let mut prev: HashMap<Point2D, Point2D> = HashMap::default();
    let mut heap = BinaryHeap::new();
    for &s in from {
        if walk.contains(&s) {
            best.insert(s, 0);
            heap.push(Reverse((0u32, s.x, s.y)));
        }
    }
    while let Some(Reverse((d, x, z))) = heap.pop() {
        let c = Point2D::new(x, z);
        if c == to {
            let mut out = vec![c];
            let mut cur = c;
            while let Some(&p) = prev.get(&cur) {
                out.push(p);
                cur = p;
            }
            return Some(out);
        }
        if best.get(&c).is_some_and(|&b| d > b) {
            continue;
        }
        for dir in CARDINALS_2D {
            let n = c + dir;
            if !walk.contains(&n) {
                continue;
            }
            let nd = d + cost(n);
            if best.get(&n).map_or(true, |&b| nd < b) {
                best.insert(n, nd);
                prev.insert(n, c);
                heap.push(Reverse((nd, n.x, n.y)));
            }
        }
    }
    None
}

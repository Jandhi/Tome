//! Ponds let into level ground. A pond spreads from a seed cell, nearest
//! cells first with noise on the distance so its edge comes out ragged, over
//! cells level with the seed. A cell only takes water when every side is held
//! by ground at least as high, so the water can't spill downhill; cells that
//! would leak stay dry and become the shore. The water sits one block below
//! the old surface.

use crate::editor::Editor;
use crate::geometry::{Point2D, Point3D, CARDINALS_2D};
use crate::minecraft::string_to_block;
use crate::noise::hash01;
use crate::util::HashSet;

/// A carved pond.
#[derive(Debug, Clone)]
pub struct Pond {
    /// The water cells, in the order they were taken.
    pub cells: Vec<Point2D>,
    /// The ground height the pond was cut into: lily pads float here.
    pub surface: i32,
}

/// How big a pond may be and what lines it.
#[derive(Debug, Clone, Copy)]
pub struct PondSize {
    /// A seed whose pond would come out smaller than this is passed over.
    pub min_cells: usize,
    pub max_cells: usize,
}

/// Carve a pond from the first of `seeds` (in the caller's order of
/// preference) that grows to at least `size.min_cells` cells of `can_fill`,
/// up to `size.max_cells`. `floor` lines the bed under the water (mud, say);
/// `None` leaves the ground as it is. `salt` picks the shape of the edge.
/// Nothing is placed when no seed works.
pub async fn carve_pond(
    editor: &Editor,
    seeds: &[Point2D],
    can_fill: &dyn Fn(Point2D) -> bool,
    size: PondSize,
    floor: Option<&str>,
    salt: u32,
) -> Option<Pond> {
    let world = editor.world();
    let height = |c: Point2D| world.get_ocean_floor_height_at(c);
    let pond = seeds.iter().find_map(|&seed| {
        let pond = plan_pond(seed, can_fill, &height, size.max_cells, salt)?;
        (pond.cells.len() >= size.min_cells).then_some(pond)
    })?;
    let water = string_to_block("minecraft:water").expect("water");
    let floor = floor.map(|f| string_to_block(f).unwrap_or_else(|| panic!("bad pond floor: {f}")));
    for &c in &pond.cells {
        if let Some(floor) = &floor {
            editor.place_block_forced(floor, Point3D::new(c.x, pond.surface - 2, c.y)).await;
        }
        editor.place_block_forced(&water, Point3D::new(c.x, pond.surface - 1, c.y)).await;
    }
    Some(pond)
}

/// The cells a pond seeded at `seed` would take, without placing anything.
fn plan_pond(
    seed: Point2D,
    can_fill: &dyn Fn(Point2D) -> bool,
    height: &dyn Fn(Point2D) -> Option<i32>,
    max_cells: usize,
    salt: u32,
) -> Option<Pond> {
    let h0 = height(seed)?;
    let holds = |c: Point2D| {
        can_fill(c)
            && height(c) == Some(h0)
            && CARDINALS_2D.iter().all(|d| height(c + *d).is_some_and(|h| h >= h0))
    };
    if !holds(seed) {
        return None;
    }
    let score = |a: &Point2D| ((a.x - seed.x).pow(2) + (a.y - seed.y).pow(2)) as f32 + 3.0 * hash01(a.x, a.y, salt);
    let mut cells: Vec<Point2D> = Vec::new();
    let mut seen: HashSet<Point2D> = HashSet::default();
    let mut frontier = vec![seed];
    seen.insert(seed);
    while cells.len() < max_cells && !frontier.is_empty() {
        frontier.sort_by(|a, b| score(a).partial_cmp(&score(b)).unwrap().then((a.x, a.y).cmp(&(b.x, b.y))));
        let c = frontier.remove(0);
        if !holds(c) {
            continue;
        }
        cells.push(c);
        for d in CARDINALS_2D {
            let n = c + d;
            if seen.insert(n) {
                frontier.push(n);
            }
        }
    }
    Some(Pond { cells, surface: h0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pond_stays_on_level_ground_and_never_borders_lower_ground() {
        // Level at 64 inside x, z in 0..10; a dip to 63 at x 6..10 (lower
        // ground the water must not border), 70 outside.
        let height = |c: Point2D| {
            Some(if !(0..10).contains(&c.x) || !(0..10).contains(&c.y) {
                70
            } else if c.x >= 6 {
                63
            } else {
                64
            })
        };
        let pond = plan_pond(Point2D::new(2, 5), &|_| true, &height, 100, 7).unwrap();
        assert_eq!(pond.surface, 64);
        assert!(!pond.cells.is_empty());
        for c in &pond.cells {
            assert_eq!(height(*c), Some(64));
            assert!(CARDINALS_2D.iter().all(|d| height(*c + *d).unwrap() >= 64), "{c:?} borders lower ground");
        }
        // Capped, and only where the caller allows.
        let pond = plan_pond(Point2D::new(2, 5), &|c| c.y >= 3, &height, 6, 7).unwrap();
        assert!(pond.cells.len() <= 6 && pond.cells.iter().all(|c| c.y >= 3));
        // A seed that would leak takes nothing.
        assert!(plan_pond(Point2D::new(5, 5), &|_| true, &height, 100, 7).is_none());
    }
}

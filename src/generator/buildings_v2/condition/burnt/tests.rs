use super::*;

/// A flat wall of `w` x `h` cells along x, all at `level`.
fn wall(w: i32, h: i32, level: usize) -> HashMap<Point3D, usize> {
    (0..w).flat_map(|x| (0..h).map(move |y| (Point3D::new(x, y, 0), level))).collect()
}

#[test]
fn lone_soot_cells_join_their_surroundings() {
    let mut levels = wall(5, 5, 0);
    levels.insert(Point3D::new(2, 2, 0), 2);
    assert_eq!(without_lone_cells(&levels), wall(5, 5, 0));
}

#[test]
fn soot_patches_keep_their_shape() {
    let mut levels = wall(6, 6, 0);
    for x in 0..6 {
        for y in 3..6 {
            levels.insert(Point3D::new(x, y, 0), 1);
        }
    }
    assert_eq!(without_lone_cells(&levels), levels);
}

#[test]
fn only_small_roof_pieces_fall() {
    let big = (0..10).map(|x| Point3D::new(x, 0, 0));
    let scrap = [Point3D::new(20, 0, 0), Point3D::new(21, 1, 0)];
    let cells: HashSet<Point3D> = big.chain(scrap).collect();
    let mut fell = small_pieces(&cells, 5);
    fell.sort_by_key(|p| p.x);
    assert_eq!(fell, scrap);
}

#[test]
fn heat_fades_with_distance_and_rises_with_height() {
    let fire = Fire { severity: 1.0, origin: Point2D::new(0, 0), reach: 10.0, floor0: 0, span: 10.0, noise: Perlin::new(1) };
    let at = |x, y| fire.spread(Point3D::new(x, y, 0));
    assert!(at(0, 0) > at(5, 0) && at(5, 0) > at(10, 0));
    assert!(at(5, 10) > at(5, 0));
}

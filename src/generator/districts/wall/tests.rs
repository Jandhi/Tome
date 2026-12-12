use super::*;
use crate::editor::World;
use crate::geometry::Rect3D;

/// Run `add_wall_points_height` over a terrain profile laid along x at z=1,
/// returning the wall-top height at each point. The profile is treated as a
/// closed loop (the wall is a ring), so test profiles are written cyclic — the
/// last and first entries are adjacent and should match terrain-wise.
fn tops_for(terrain: &[i32]) -> Vec<i32> {
    let n = terrain.len() as i32;
    let build_area =
        Rect3D::from_points(Point3D::new(0, 0, 0), Point3D::new(n + 2, 320, 4));
    let world = World::synthetic(build_area, 64);
    let mut editor = world.get_offline_editor();

    let mut heights = HashSet::default();
    let mut wall_points = Vec::new();
    for (i, &h) in terrain.iter().enumerate() {
        wall_points.push(Point2D::new(i as i32, 1));
        heights.insert(Point3D::new(i as i32, h, 1));
    }
    editor.world_mut().set_heights(&heights);

    add_wall_points_height(&wall_points, &mut editor)
        .iter()
        .map(|p| p.y)
        .collect()
}

/// Assert the wall-top invariants over a cyclic terrain profile:
/// (1) bounded height — the top stays within the two-sided budget around its
///     resting height (`WALL_HEIGHT - MAX_WALL_DROP .. WALL_HEIGHT + MAX_WALL_RAISE`
///     above terrain), so the wall always covers the ground and never towers off;
/// (2) walkable where affordable — a step larger than 1 may only appear where a
///     cell has hit a budget boundary (terrain genuinely too steep). Anywhere the
///     budget has slack, adjacent tops differ by at most 1, bridgeable by a single
///     stair/slab.
fn assert_invariants(terrain: &[i32]) {
    let tops = tops_for(terrain);
    let n = terrain.len();
    assert_eq!(tops.len(), n);
    let at_budget = |i: usize| {
        tops[i] == terrain[i] + WALL_HEIGHT + MAX_WALL_RAISE
            || tops[i] == terrain[i] + WALL_HEIGHT - MAX_WALL_DROP
    };
    for i in 0..n {
        assert!(
            tops[i] >= terrain[i] + WALL_HEIGHT - MAX_WALL_DROP,
            "point {i}: top {} below the drop budget over terrain {} (profile {terrain:?})",
            tops[i], terrain[i],
        );
        assert!(
            tops[i] <= terrain[i] + WALL_HEIGHT + MAX_WALL_RAISE,
            "point {i}: top {} above the raise budget over terrain {} (profile {terrain:?})",
            tops[i], terrain[i],
        );
    }
    for i in 0..n {
        let j = (i + 1) % n;
        if (tops[i] - tops[j]).abs() > 1 {
            assert!(
                at_budget(i) || at_budget(j),
                "unwalkable step {} -> {} between {i} and {j} with budget to spare (profile {terrain:?})",
                tops[i], tops[j],
            );
        }
    }
}

#[test]
fn flat_terrain_is_uniform() {
    let tops = tops_for(&[64; 10]);
    assert!(tops.iter().all(|&t| t == 64 + WALL_HEIGHT));
}

#[test]
fn smooth_profiles_hold_invariants() {
    assert_invariants(&[64; 8]);
    assert_invariants(&[64, 65, 66, 67, 66, 65, 64, 63]); // gentle hill (cyclic)
    assert_invariants(&[64, 65, 64, 65, 64, 65, 64, 65]); // rolling
}

#[test]
fn cliffs_hold_invariants() {
    assert_invariants(&[64, 64, 64, 90, 90, 90, 64, 64, 64]); // up- then down-cliff
    assert_invariants(&[64, 90, 64, 90, 64, 90, 64, 90]); // alternating spikes
    assert_invariants(&[64, 64, 100, 100, 64, 64]); // tall plateau
}

#[test]
fn moderate_change_is_fully_walkable() {
    // A rise of 8 fits inside the combined two-sided budget (drop + raise = 14),
    // so given room to ramp it is split into a dip on the high side and a climb on
    // the low side and spread into 1-per-cell steps — no unclimbable step anywhere.
    let terrain = [64, 64, 64, 64, 64, 64, 72, 72, 72, 72, 72, 72];
    let tops = tops_for(&terrain);
    let n = tops.len();
    for i in 0..n {
        let j = (i + 1) % n;
        assert!(
            (tops[i] - tops[j]).abs() <= 1,
            "step {} -> {} at {i}->{j} should be walkable (tops {tops:?})",
            tops[i], tops[j],
        );
    }
}

#[test]
fn steep_change_splits_budget_both_ways() {
    // A +20 plateau outruns even the combined budget. The wall both dips below
    // resting on the high side and rises above it on the low side to shrink the
    // gap as far as the budget allows, leaving a residual step at each edge.
    let terrain = [64, 64, 64, 64, 84, 84, 84, 84, 64, 64];
    let tops = tops_for(&terrain);
    let n = tops.len();
    // Low-side approach rises above resting height (uses the raise budget) ...
    assert!(
        tops[3] > 64 + WALL_HEIGHT,
        "low approach should rise above resting (tops {tops:?})",
    );
    // ... and the high plateau dips below resting height (uses the drop budget).
    assert!(
        tops[4] < 84 + WALL_HEIGHT,
        "high side should dip below resting (tops {tops:?})",
    );
    let big_steps = (0..n)
        .filter(|&i| (tops[i] - tops[(i + 1) % n]).abs() > 1)
        .count();
    assert_eq!(big_steps, 2, "a plateau leaves one residual step up and one down (tops {tops:?})");
    assert_invariants(&terrain);
}

// ---- wall-ring tracing ----

/// A solid axis-aligned rectangle of cells [x0,x1) × [z0,z1).
fn filled_rect(x0: i32, z0: i32, x1: i32, z1: i32) -> HashSet<Point2D> {
    let mut set = HashSet::default();
    for x in x0..x1 {
        for z in z0..z1 {
            set.insert(Point2D::new(x, z));
        }
    }
    set
}

/// Every consecutive pair (including the wrap) is 4-adjacent — i.e. the ring
/// has no diagonal seam.
fn assert_four_connected_ring(loop_: &[Point2D]) {
    let n = loop_.len();
    for i in 0..n {
        let a = loop_[i];
        let b = loop_[(i + 1) % n];
        let d = (a.x - b.x).abs() + (a.y - b.y).abs();
        assert_eq!(d, 1, "non-4-connected step {a:?} -> {b:?}");
    }
}

#[test]
fn rectangle_traces_one_closed_4connected_loop() {
    let region = filled_rect(0, 0, 10, 6);
    let loops = trace_wall_loops(&region);
    assert_eq!(loops.len(), 1, "a solid rectangle is one ring");
    let ring = &loops[0];
    assert_four_connected_ring(ring);
    // The boundary of a 10×6 rectangle is its perimeter cells: 2*(10+6) - 4 = 28.
    let unique: HashSet<_> = ring.iter().cloned().collect();
    assert_eq!(unique.len(), 28, "ring should be exactly the perimeter cells");
    // Every traced cell is inside the region (no spurious outside cells here).
    assert!(ring.iter().all(|p| region.contains(p)));
}

#[test]
fn no_boundary_cell_is_dropped() {
    // The old greedy walk discarded arcs on a dead end; assert every edge cell
    // of the region appears in some traced loop.
    let region = filled_rect(0, 0, 14, 9);
    let edge = get_edge(&region);
    let traced: HashSet<Point2D> =
        trace_wall_loops(&region).into_iter().flatten().collect();
    for e in &edge {
        assert!(traced.contains(e), "edge cell {e:?} was dropped from the wall ring");
    }
}

#[test]
fn diagonal_corner_is_seam_filled() {
    // An L / staircase region forces a diagonal step in the raw contour; the
    // densified ring must still be fully 4-connected (Bug 3).
    let mut region = filled_rect(0, 0, 8, 8);
    // Carve a stepped notch out of a corner to create diagonal boundary runs.
    region.remove(&Point2D::new(7, 0));
    region.remove(&Point2D::new(7, 1));
    region.remove(&Point2D::new(6, 0));
    let loops = trace_wall_loops(&region);
    assert_eq!(loops.len(), 1);
    assert_four_connected_ring(&loops[0]);
}

#[test]
fn separate_blobs_become_separate_loops() {
    let mut region = filled_rect(0, 0, 8, 8);
    region.extend(filled_rect(20, 20, 28, 28));
    let loops = trace_wall_loops(&region);
    assert_eq!(loops.len(), 2, "two disjoint blobs -> two rings");
    for ring in &loops {
        assert_four_connected_ring(ring);
    }
}

#[test]
fn tiny_specks_are_dropped() {
    // A lone 2×2 blob is below MIN_WALL_LOOP and should not yield a ring.
    let region = filled_rect(0, 0, 2, 2);
    assert!(trace_wall_loops(&region).is_empty());
}

// ---- walkway support fill (Plan A) ----

/// `walkway_support_columns` mirror of the cap → support-block mapping used in
/// the assertions below: the highest full block under a cell's slab cap.
fn support_top(h: f64) -> i32 {
    h.floor() as i32 - 1
}

/// Build a height map laid along x at z=0 from a surface profile.
fn heights_along_x(surfaces: &[f64]) -> HashMap<Point2D, f64> {
    surfaces
        .iter()
        .enumerate()
        .map(|(i, &h)| (Point2D::new(i as i32, 0), h))
        .collect()
}

/// The core invariant: between any two orthogonally adjacent walkway cells the
/// taller one's fill must reach down to at least the shorter one's support top,
/// so the connecting vertical face is solid (no walkway hole). Also every cell
/// keeps at least one support block.
fn assert_no_open_faces(heights: &HashMap<Point2D, f64>) {
    let cols: HashMap<Point2D, (i32, i32)> = walkway_support_columns(heights)
        .into_iter()
        .map(|(p, bottom, top)| (p, (bottom, top)))
        .collect();
    for (&point, &(bottom, top)) in &cols {
        assert!(bottom <= top, "cell {point:?} has empty support span");
        for direction in CARDINALS_2D {
            let neighbour = point + Point2D::from(direction);
            let Some(&(_nb_bottom, nb_top)) = cols.get(&neighbour) else {
                continue;
            };
            if top >= nb_top {
                // This cell is the taller (or equal) one: its fill must cover
                // the neighbour's top so the shared face has no air gap.
                assert!(
                    bottom <= nb_top,
                    "open face between {point:?} (fill {bottom}..={top}) and \
                     {neighbour:?} (top {nb_top})",
                );
            }
        }
    }
}

#[test]
fn flat_walkway_each_cell_self_supported() {
    let heights = heights_along_x(&[70.0; 6]);
    for (_p, bottom, top) in walkway_support_columns(&heights) {
        assert_eq!(bottom, top, "flat run needs only a single support block");
        assert_eq!(top, support_top(70.0));
    }
    assert_no_open_faces(&heights);
}

#[test]
fn gentle_slope_has_no_open_faces() {
    assert_no_open_faces(&heights_along_x(&[70.0, 71.0, 72.0, 73.0, 74.0]));
    // half-step slabs (top-slab fractional surfaces) interleaved
    assert_no_open_faces(&heights_along_x(&[70.0, 70.49, 71.0, 71.49, 72.0]));
}

#[test]
fn cliff_face_is_filled_solid() {
    // A gap-guard cliff: a sudden ~18-block jump mid-run. The fill must bridge
    // the whole face rather than leaving it open (the screenshot holes).
    let heights = heights_along_x(&[70.0, 71.0, 72.0, 90.0, 91.0, 92.0]);
    assert_no_open_faces(&heights);
    // The tall cell at the cliff must drop its fill all the way to the low side.
    let cols: HashMap<Point2D, (i32, i32)> = walkway_support_columns(&heights)
        .into_iter()
        .map(|(p, b, t)| (p, (b, t)))
        .collect();
    let (bottom, _top) = cols[&Point2D::new(3, 0)];
    assert!(
        bottom <= support_top(72.0),
        "cliff cell fill {bottom} should reach the low neighbour's top {}",
        support_top(72.0),
    );
}

#[test]
fn two_dimensional_walkway_band_has_no_open_faces() {
    // A 3-wide band that steps up along its length — exercises both axes.
    let mut heights = HashMap::default();
    for x in 0..8 {
        let surface = 64.0 + x as f64; // 1 per cell along x
        for z in 0..3 {
            heights.insert(Point2D::new(x, z), surface);
        }
    }
    assert_no_open_faces(&heights);
}

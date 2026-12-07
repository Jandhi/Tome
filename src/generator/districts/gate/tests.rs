use super::*;
use crate::editor::World;
use crate::geometry::Rect3D;

/// Build an offline editor over a flat synthetic world, then overwrite the
/// heightmap from the supplied (x, terrain-height) profile laid along z=1.
fn editor_with_terrain(terrain: &[i32]) -> Editor {
    let n = terrain.len() as i32;
    let build_area = Rect3D::from_points(Point3D::new(0, 0, 0), Point3D::new(n + 2, 320, 4));
    let world = World::synthetic(build_area, 64);
    let mut editor = world.get_offline_editor();

    let mut heights = HashSet::default();
    for (x, &h) in terrain.iter().enumerate() {
        heights.insert(Point3D::new(x as i32, h, 1));
    }
    editor.world_mut().set_heights(&heights);
    editor
}

/// Straight wall along x at z=1, with the given wall-top heights.
fn wall_along_x(tops: &[i32]) -> Vec<Point3D> {
    tops.iter()
        .enumerate()
        .map(|(x, &y)| Point3D::new(x as i32, y, 1))
        .collect()
}

fn cand(index: usize, score: f64) -> GateCandidate {
    GateCandidate { index, score }
}

#[test]
fn n_math_uses_ceil() {
    // Spread plenty of well-separated candidates so the spacing floor never limits
    // the count; only the ceil(N) target should. Derived from the constants so
    // retuning GATE_TARGET_SPACING / MIN_GATE_SPACING can't silently break this.
    let spacing = (2 * MIN_GATE_SPACING).max(1);
    let make = |loop_len: usize| {
        let mut cands: Vec<GateCandidate> = (0..loop_len / spacing)
            .map(|k| cand(k * spacing, (loop_len - k) as f64))
            .collect();
        select_gates(&mut cands, loop_len, true).len()
    };
    // Expected = ceil(len / target), capped by how many spaced candidates exist.
    let expect = |loop_len: usize| {
        let n = ((loop_len as f64 / GATE_TARGET_SPACING as f64).ceil() as usize).max(1);
        n.min(loop_len / spacing)
    };
    for loop_len in [300, 1000, 2500, 2001] {
        assert_eq!(make(loop_len), expect(loop_len), "loop_len {loop_len}");
    }
}

#[test]
fn spacing_floor_excludes_neighbours() {
    // Two top candidates 40 apart -> only one survives the 150 floor.
    let mut close = vec![cand(100, 10.0), cand(140, 9.0)];
    let sel = select_gates(&mut close, 5000, true);
    assert_eq!(sel.len(), 1);
    assert_eq!(sel[0], 100); // the higher-scoring one wins

    // 200 apart -> both fit.
    let mut far = vec![cand(100, 10.0), cand(300, 9.0)];
    let sel = select_gates(&mut far, 5000, true);
    assert_eq!(sel, vec![100, 300]);
}

#[test]
fn ring_distance_wraps_on_closed_loops() {
    // Candidates near index 0 and near the end are close around the ring.
    let mut cands = vec![cand(5, 10.0), cand(95, 9.0)];
    let sel = select_gates(&mut cands, 100, true);
    assert_eq!(sel.len(), 1, "wrap distance 10 < {MIN_GATE_SPACING}, only one gate");

    // On an open loop the same indices are far apart (distance 90).
    let mut cands = vec![cand(5, 10.0), cand(95, 9.0)];
    let sel = select_gates(&mut cands, 100, false);
    assert_eq!(sel.len(), 1, "open-loop distance 90 still < 150");

    // Open loop, indices far enough apart and a loop long enough for N>=2 -> both fit.
    let mut cands = vec![cand(5, 10.0), cand(200, 9.0)];
    let sel = select_gates(&mut cands, 2000, false);
    assert_eq!(sel, vec![5, 200]);
}

#[test]
fn flat_beats_bumpy() {
    // Section A (x 0..30): flat wall top. Section B (x 30..60): wall top
    // alternates by 1 — still gate-valid (endpoints equal) but bumpier.
    let mut tops = vec![74; 60];
    for x in 30..60 {
        if x % 2 == 1 {
            tops[x] = 75;
        }
    }
    let editor = editor_with_terrain(&[64; 60]); // flat ground everywhere
    let wall = wall_along_x(&tops);

    let cands = gate_candidates(&wall, &editor, None, &HashSet::default(), false);
    assert!(!cands.is_empty());
    let best = cands
        .iter()
        .max_by(|a, b| a.score.partial_cmp(&b.score).unwrap())
        .unwrap();
    // The best candidate must sit fully inside the flat section's flatness window.
    assert!(
        best.index + GATE_SIZE as usize + FLATNESS_PAD <= 30,
        "best candidate {} fell outside the flat section",
        best.index
    );
}

#[test]
fn barely_valid_candidates_still_selected() {
    // Wall top steps by exactly 1 at every other point: each gate run has
    // endpoints differing by <= 1, so it is barely valid but never flat.
    let tops: Vec<i32> = (0..40).map(|x| 64 + (x % 2)).collect();
    let editor = editor_with_terrain(&[64; 40]);
    let wall = wall_along_x(&tops);

    let mut cands = gate_candidates(&wall, &editor, None, &HashSet::default(), false);
    assert!(!cands.is_empty(), "barely-valid spots must still be candidates");
    let sel = select_gates(&mut cands, wall.len(), false);
    assert!(!sel.is_empty(), "a gate must still be placed when only weak spots exist");
}

#[test]
fn gate_banners_face_along_the_passage_on_the_jambs() {
    let centre = Point3D::new(10, 64, 20);
    for passage in [Cardinal::North, Cardinal::East, Cardinal::South, Cardinal::West] {
        let along: Point2D = passage.into();
        let across: Point2D = passage.rotate_right().into();
        for (half_width, half_depth) in [(3, 2), (3, 0)] {
            let mounts = gate_banner_mounts(centre, passage, half_width, half_depth);
            assert_eq!(mounts.len(), 4);
            for m in &mounts {
                // Never edge-on: every banner faces one way or the other along
                // the passage.
                assert!(m.facing == passage || m.facing == passage.opposite(), "{passage:?}: {m:?}");
                // Hung in front of its jamb, at banner height.
                let out: Point2D = m.facing.into();
                assert_eq!(m.banner.drop_y(), m.jamb.drop_y() + out);
                assert_eq!((m.banner.y, m.jamb.y), (centre.y + 3, centre.y + 3));
                // On a jamb beside the opening, not in the passage, and in
                // front of the gatehouse face it looks out from.
                let d = m.banner.drop_y() - centre.drop_y();
                let side = d.x * across.x + d.y * across.y;
                let depth = d.x * along.x + d.y * along.y;
                assert_eq!(side.abs(), half_width, "{passage:?}: {m:?}");
                let facing_sign = if m.facing == passage { 1 } else { -1 };
                assert_eq!(depth, facing_sign * (half_depth + 1), "{passage:?}: {m:?}");
            }
            // Both jambs, on both faces.
            let mut cells: Vec<_> = mounts.iter().map(|m| (m.banner.x, m.banner.z)).collect();
            cells.sort();
            cells.dedup();
            assert_eq!(cells.len(), 4);
        }
    }
}

/// A thin wall and a palisade, each run along x and along z on a flat world:
/// the one gate must record a passage crossing the wall and banners that face
/// along it, each hanging from a cell of the wall line just past the opening.
#[tokio::test]
async fn thin_and_palisade_gate_banners_hang_on_the_wall() {
    use crate::data::Loadable;
    use crate::generator::materials::Material;
    let materials = Material::load().expect("load materials");
    let structures = Structure::load().expect("load structures");
    for palisade in [false, true] {
        for along_z in [false, true] {
            let build_area = Rect3D::from_points(Point3D::new(0, 0, 0), Point3D::new(40, 320, 40));
            let mut editor = World::synthetic(build_area, 64).get_offline_editor();
            let wall: Vec<Point3D> = (5..35)
                .map(|t| if along_z { Point3D::new(20, 64, t) } else { Point3D::new(t, 64, 20) })
                .collect();
            let mut rng = RNG::new(1);
            let mut placer_rng = RNG::new(2);
            let mut placer = Placer::new(&materials, &mut placer_rng);
            let material = MaterialId::new("oak_planks".to_string());
            build_wall_gate(
                &wall, &mut editor, &mut rng, &mut placer, &material,
                true, palisade, None, None, &structures, 10, None,
            ).await;

            let world = editor.world();
            let label = format!("palisade={palisade} along_z={along_z}");
            assert_eq!(world.gate_locations.len(), 1, "{label}");
            let (centre, passage) = world.gate_locations[0];
            let crosses = if along_z {
                matches!(passage, Cardinal::East | Cardinal::West)
            } else {
                matches!(passage, Cardinal::North | Cardinal::South)
            };
            assert!(crosses, "{label}: passage {passage:?} does not cross the wall");
            assert_eq!(world.gate_banner_mounts.len(), 4, "{label}");
            for &(cell, facing) in &world.gate_banner_mounts {
                assert!(facing == passage || facing == passage.opposite(), "{label}: {cell:?} faces {facing:?}");
                let jamb = cell.drop_y() - Point2D::from(facing);
                let on_wall = if along_z { jamb.x == 20 } else { jamb.y == 20 };
                let off_centre = if along_z { jamb.y - centre.z } else { jamb.x - centre.x };
                assert!(on_wall && off_centre.abs() == 3, "{label}: jamb {jamb:?} for gate at {centre:?}");
            }
        }
    }
}

#[test]
fn water_run_is_rejected() {
    let editor = editor_with_terrain(&[64; 20]);
    let wall = wall_along_x(&[74; 20]);

    // Mark a stretch as WaterWall via enhanced points; runs covering it are rejected.
    let enhanced: Vec<(Point3D, Vec<Cardinal>, WallType)> = wall
        .iter()
        .enumerate()
        .map(|(x, &p)| {
            let wt = if (8..12).contains(&x) {
                WallType::WaterWall
            } else {
                WallType::Standard
            };
            (p, vec![Cardinal::East], wt)
        })
        .collect();

    let cands = gate_candidates(&wall, &editor, Some(&enhanced), &HashSet::default(), false);
    // No candidate's 7-run may overlap indices 8..12.
    for c in &cands {
        let overlaps = (c.index..c.index + GATE_SIZE as usize).any(|a| (8..12).contains(&a));
        assert!(!overlaps, "candidate {} overlaps the water stretch", c.index);
    }
}

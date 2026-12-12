use super::*;

fn make_grid(rects: &[Rect2D]) -> (Vec<Vec<bool>>, Point2D, usize, usize) {
    let (grid, offset) = rasterize(rects);
    let w = grid.len();
    let h = grid[0].len();
    (grid, offset, w, h)
}

/// Renders the rasterized grid with the polygon outline overlaid.
/// '#' = filled cell, '.' = empty, '+' = vertex on corner grid,
/// '-'/'|' = edge segment on corner grid.
///
/// The output interleaves cell rows with corner rows:
/// corner row: + - + - +
/// cell row:   | # | . |
/// corner row: + - + - +
fn render_overlay(grid: &[Vec<bool>], w: usize, h: usize, verts: &[(i32, i32)]) -> String {
    // Build set of edges between consecutive vertices
    let mut corner_marks = vec![vec![' '; w + 1]; h + 1];
    let mut h_edges = vec![vec![false; w]; h + 1]; // horizontal edge at corner row z, from x to x+1
    let mut v_edges = vec![vec![false; w + 1]; h]; // vertical edge at corner col x, from z to z+1

    let n = verts.len();
    for i in 0..n {
        let (x0, z0) = verts[i];
        let (x1, z1) = verts[(i + 1) % n];
        corner_marks[z0 as usize][x0 as usize] = '+';

        if z0 == z1 {
            // Horizontal edge
            let (a, b) = if x0 < x1 { (x0, x1) } else { (x1, x0) };
            for x in a..b {
                h_edges[z0 as usize][x as usize] = true;
            }
        } else {
            // Vertical edge
            let (a, b) = if z0 < z1 { (z0, z1) } else { (z1, z0) };
            for z in a..b {
                v_edges[z as usize][x0 as usize] = true;
            }
        }
    }
    // Mark last vertex too
    if let Some(&(x, z)) = verts.last() {
        corner_marks[z as usize][x as usize] = '+';
    }

    let mut lines = Vec::new();

    for z in 0..=h {
        // Corner row
        let mut row = String::new();
        for x in 0..=w {
            if corner_marks[z][x] == '+' {
                row.push('+');
            } else {
                row.push(' ');
            }
            if x < w {
                if h_edges[z][x] {
                    row.push('-');
                } else {
                    row.push(' ');
                }
            }
        }
        lines.push(row);

        // Cell row (between corner row z and z+1)
        if z < h {
            let mut row = String::new();
            for x in 0..=w {
                if v_edges[z][x] {
                    row.push('|');
                } else {
                    row.push(' ');
                }
                if x < w {
                    if grid[x][z] {
                        row.push('#');
                    } else {
                        row.push('.');
                    }
                }
            }
            lines.push(row);
        }
    }

    lines.join("\n")
}

#[test]
fn merge_single_rect() {
    let core = Rect2D::from_points(Point2D::new(0, 0), Point2D::new(4, 3));
    let layout = Layout { core, wings: vec![] };
    let footprint = merge_layout(&layout);

    let (grid, _, w, h) = make_grid(&[core]);
    let local_verts = walk_boundary(&grid, w, h);

    println!("Single 5x4 rect:");
    println!("{}", render_overlay(&grid, w, h, &local_verts));
    println!("Vertices: {:?}", footprint.vertices());

    assert_eq!(footprint.vertices().len(), 4);
    assert_eq!(footprint.filled_points().len(), core.area() as usize);
}

#[test]
fn merge_l_shape() {
    let core = Rect2D::from_points(Point2D::new(0, 0), Point2D::new(6, 4));
    let wing = Rect2D::from_points(Point2D::new(7, 2), Point2D::new(9, 4));
    let layout = Layout { core, wings: vec![wing] };
    let footprint = merge_layout(&layout);

    let rects = layout.rects();
    let (grid, _, w, h) = make_grid(&rects);
    let local_verts = walk_boundary(&grid, w, h);

    println!("L-shape (7x5 core + 3x3 wing on right):");
    println!("{}", render_overlay(&grid, w, h, &local_verts));
    println!("Vertices: {:?}", footprint.vertices());

    assert_eq!(footprint.vertices().len(), 6);
    assert_eq!(footprint.filled_points().len(), (core.area() + wing.area()) as usize);
}

#[test]
fn merge_t_shape() {
    let core = Rect2D::from_points(Point2D::new(0, 2), Point2D::new(8, 5));
    let wing = Rect2D::from_points(Point2D::new(2, 0), Point2D::new(6, 1));
    let layout = Layout { core, wings: vec![wing] };
    let footprint = merge_layout(&layout);

    let rects = layout.rects();
    let (grid, _, w, h) = make_grid(&rects);
    let local_verts = walk_boundary(&grid, w, h);

    println!("T-shape (9x4 core + 5x2 wing on top center):");
    println!("{}", render_overlay(&grid, w, h, &local_verts));
    println!("Vertices: {:?}", footprint.vertices());

    assert_eq!(footprint.vertices().len(), 8);
}

#[test]
fn merge_u_shape() {
    let core = Rect2D::from_points(Point2D::new(0, 0), Point2D::new(8, 4));
    let wing_l = Rect2D::from_points(Point2D::new(0, 5), Point2D::new(2, 7));
    let wing_r = Rect2D::from_points(Point2D::new(6, 5), Point2D::new(8, 7));
    let layout = Layout { core, wings: vec![wing_l, wing_r] };
    let footprint = merge_layout(&layout);

    let rects = layout.rects();
    let (grid, _, w, h) = make_grid(&rects);
    let local_verts = walk_boundary(&grid, w, h);

    println!("U-shape (9x5 core + two 3x3 wings below):");
    println!("{}", render_overlay(&grid, w, h, &local_verts));
    println!("Vertices: {:?}", footprint.vertices());

    assert_eq!(footprint.vertices().len(), 8);
}

#[test]
fn merge_gallery() {
    use crate::noise::RNG;
    use super::super::{Plot, SizeClass};
    use super::super::generate::{generate_layouts, select_layout, score_layout};

    let bounds = Rect2D::from_points(Point2D::new(0, 0), Point2D::new(19, 19));
    let plot = Plot::fully_usable(bounds);

    for (name, class) in [
        ("HOUSE", SizeClass::House),
        ("HALL", SizeClass::Hall),
        ("MANOR", SizeClass::Manor),
    ] {
        println!("\n========== {} ==========", name);
        for seed in [1, 42, 77, 123, 256, 512] {
            let mut rng = RNG::new(seed);
            if let Some(result) = generate_layouts(&mut rng, &plot, &class, 4, 4, 0) {
                let mut select_rng = rng.derive();
                if let Some(winner) = select_layout(&mut select_rng, &result.layouts, result.target_area, &result.candidate, class.min_side() * class.min_side()) {
                    let score = score_layout(&winner, result.target_area, &result.candidate);
                    let footprint = merge_layout(&winner);
                    let rects = winner.rects();
                    let (grid, _, w, h) = make_grid(&rects);
                    let local_verts = walk_boundary(&grid, w, h);

                    println!("\nseed={} {}x{} +{}w a={} s={:.2} verts={}",
                        seed, winner.core.length(), winner.core.width(),
                        winner.wings.len(), winner.total_area(), score,
                        footprint.vertices().len());
                    println!("{}", render_overlay(&grid, w, h, &local_verts));
                }
            }
        }
    }
}

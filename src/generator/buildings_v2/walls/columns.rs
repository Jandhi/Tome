//! Columns: Japanese post-and-beam depth. The posts stand one block out from
//! the wall line, so the walls read as recessed bays between them, the way
//! hand-built Japanese houses do:
//!
//! - **Columns**: a log column one block outside each end of every wall run
//!   (a log column in the diagonal cell at a convex corner, shared by both
//!   faces; fence posts one per face, either side of the corner post, with a
//!   corner stud in the diagonal cell joining them) and at
//!   even spacing along it
//!   (bays of about three to four blocks), never in front of a door or
//!   window. A column runs from the floor to the beam line above it (or to
//!   the eave, where the roof already fills the beam line); an upper storey's
//!   column only goes up where the one below stands, so none float.
//! - **Tie-beams** (*nuki*): at each storey's beam line, a horizontal log one
//!   block out runs between the first and last column of the run, in line
//!   with the frame's crossbeam. Under the roof the eave is the band, so the
//!   beam only fills where the eave leaves air.
//! - **Stone feet**: a ground-floor column's bottom block is the palette's
//!   stone, carried down to the terrain where it is lower (a few blocks at
//!   most).
//!
//! Runs once the roof and openings are in, and only fills air outside the
//! house: never a cell any floor at or below fills, never a road or the
//! terrain, never a block already placed (a paper wall's shelves, a roof
//! eave), so a paper run keeps its panels whole. Everything here is shell, so
//! it weathers with the house.

use crate::util::HashSet;

use crate::generator::BuildClaim;
use crate::generator::materials::{MaterialId, MaterialPlacer, MaterialRole, Placer};
use crate::geometry::{Point2D, Point3D};
use crate::minecraft::BlockForm;

use super::super::frame::Frame;
use super::super::pipeline::BuildCtx;
use super::segments::{segment_cells, WallSegments};

/// Most blocks of stone under a ground-floor column, down to the terrain.
const MAX_FOOT: i32 = 3;
/// Target bay width between columns, in blocks.
const BAY: f32 = 3.5;

fn axis(a: &str) -> std::collections::HashMap<String, String> {
    [("axis".to_string(), a.to_string())].into_iter().collect()
}

/// Indices along a run of `len` cells that get a column: both ends, and
/// evenly spaced between them, each nudged off `blocked` (opening) cells.
fn column_indices(len: i32, blocked: &HashSet<i32>, corners_only: bool) -> Vec<i32> {
    let last = len - 1;
    let mut picks = vec![0, last];
    let bays = if corners_only { 1 } else { ((last as f32) / BAY).round().max(1.0) as i32 };
    for j in 1..bays {
        let target = (j as f32 * last as f32 / bays as f32).round() as i32;
        let spot = [target, target - 1, target + 1]
            .into_iter()
            .find(|&i| i > 1 && i < last - 1 && !blocked.contains(&i) && !picks.iter().any(|&p| (p - i).abs() < 2));
        picks.extend(spot);
    }
    picks.retain(|i| !blocked.contains(i));
    picks.sort_unstable();
    picks
}

pub async fn place_columns(ctx: &mut BuildCtx<'_>, frame: &Frame, wall_segs: &WallSegments) {
    let palette = ctx.palette;
    let data = ctx.data;
    // Debug while the look is settled: `TOME_COLUMNS=log|fence|corners|fence_corners`.
    let style = std::env::var("TOME_COLUMNS").unwrap_or_else(|_| "fence".to_string());
    let slim = style.starts_with("fence");
    let corners_only = style.ends_with("corners");
    // Slim columns are fences of the frame's planks, tied by a top slab.
    let plank_id = [MaterialRole::PrimaryWood, MaterialRole::SecondaryWood]
        .into_iter()
        .filter_map(|r| palette.get_material(r))
        .find(|id| data.materials.get(*id).is_some_and(|m| m.has_form(&BlockForm::Fence) && m.has_form(&BlockForm::Slab)))
        .cloned();
    let slim = slim && plank_id.is_some();
    let log_id: MaterialId = palette
        .get_material(MaterialRole::WoodPillar)
        .or_else(|| palette.get_material(MaterialRole::PrimaryWood))
        .expect("No wood pillar or primary wood material")
        .clone();
    let has_axis = crate::minecraft::BlockID::from(log_id.as_str()).is_axis_block();
    let stone_id = [MaterialRole::PrimaryStone, MaterialRole::SecondaryStone]
        .into_iter()
        .filter_map(|r| palette.get_material(r))
        .find(|id| data.materials.get(*id).is_some_and(|m| m.has_form(&BlockForm::Block)))
        .cloned();

    let editor = &*ctx.editor;
    let mut r1 = ctx.rng.derive();
    let mut r2 = ctx.rng.derive();
    let mut log = MaterialPlacer::new(Placer::new(&data.materials, &mut r1), log_id);
    let mut stone = stone_id.filter(|_| !slim).map(|id| MaterialPlacer::new(Placer::new(&data.materials, &mut r2), id));
    let mut r3 = ctx.rng.derive();
    let mut plank = plank_id.map(|id| MaterialPlacer::new(Placer::new(&data.materials, &mut r3), id));
    let top_slab: std::collections::HashMap<String, String> = [("type".to_string(), "top".to_string())].into_iter().collect();

    let floors = frame.max_floors().max(1);
    // Per floor, every cell the house fills at that floor or below.
    let mut inside: Vec<HashSet<Point2D>> = Vec::new();
    for f in 0..floors {
        let mut cells = inside.last().cloned().unwrap_or_default();
        cells.extend(frame.filled_points_at_floor(f));
        inside.push(cells);
    }
    let world = editor.world();
    let ground_ok = |p: Point2D, y: i32| {
        world.is_in_bounds_2d(p)
            && !matches!(world.get_claim(p), Some(BuildClaim::Path(_) | BuildClaim::PathPlanned(_) | BuildClaim::Wall | BuildClaim::Gate | BuildClaim::Structure(_)))
            && world.get_height_at(p).map_or(false, |h| h <= y)
    };
    let air = |p: Point3D| editor.placed_block(p).map_or(true, |b| b.id.is_air());

    // Columns standing per floor, so an upper storey's only goes up on one.
    let mut standing: Vec<HashSet<Point2D>> = vec![HashSet::default(); floors as usize];
    let y_axis = axis("y");

    // Floors in order, so the floor below is known first.
    let mut segs: Vec<_> = wall_segs.segments.iter().collect();
    segs.sort_by_key(|s| s.floor);
    for seg in segs {
        let cells = segment_cells(seg);
        if cells.len() < 3 {
            continue;
        }
        let f = seg.floor as usize;
        let inside = &inside[f.min(inside.len() - 1)];
        let out: Point2D = (-seg.facing).into();
        let blocked: HashSet<i32> =
            seg.openings.iter().flat_map(|o| (o.offset as i32)..(o.offset + o.width) as i32).collect();
        let top = seg.base_y + seg.height as i32; // the beam line
        let beam_axis = axis(if cells[1].x != cells[0].x { "x" } else { "z" });

        let along = cells[1] - cells[0];
        let last = cells.len() as i32 - 1;
        // A run's end at a convex corner puts its column in the diagonal
        // cell, shared with the run round the corner, so a corner has one
        // column with both tie-beams meeting it rather than a pair.
        let convex = |end: Point2D, beyond: Point2D| !inside.contains(&(end + beyond));
        // Fence posts stay beside the corner post instead, one per face.
        let start_corner = !slim && convex(cells[0], -along);
        let end_corner = !slim && convex(cells[last as usize], along);

        // Fence posts get a corner stud in the diagonal cell too, joining
        // the two beside the corner post into one wrapped corner.
        if slim {
            let ends = [(convex(cells[0], -along), cells[0] + out - along),
                        (convex(cells[last as usize], along), cells[last as usize] + out + along)];
            for (is_corner, p) in ends {
                if !is_corner || standing[f].contains(&p) || inside.contains(&p) {
                    continue;
                }
                if f > 0 && !standing[f - 1].contains(&p) || f == 0 && !ground_ok(p, seg.base_y) {
                    continue;
                }
                if !(seg.base_y..top).all(|y| air(Point3D::new(p.x, y, p.y))) {
                    continue;
                }
                let reach = if air(Point3D::new(p.x, top, p.y)) { top } else { top - 1 };
                let ground = world.get_height_at(p).unwrap_or(seg.base_y);
                let low = if f == 0 { (seg.base_y - MAX_FOOT).max(ground).min(seg.base_y) } else { seg.base_y };
                for y in low..=reach {
                    let at = Point3D::new(p.x, y, p.y);
                    if let Some(plank) = plank.as_mut().filter(|_| air(at)) {
                        plank.place_block(editor, at, BlockForm::Fence, None, None).await;
                    }
                }
                standing[f].insert(p);
            }
        }

        // Indices along the run (-1 and len for the corner columns) that
        // have a column standing, for the tie-beam.
        let mut placed: Vec<i32> = Vec::new();
        for i in column_indices(cells.len() as i32, &blocked, corners_only) {
            let (p, mark) = match i {
                0 if start_corner => (cells[0] + out - along, -1),
                i if i == last && end_corner => (cells[last as usize] + out + along, last + 1),
                i => (cells[i as usize] + out, i),
            };
            if standing[f].contains(&p) {
                // The run round the corner already put it up.
                placed.push(mark);
                continue;
            }
            if inside.contains(&p) || (f > 0 && !standing[f - 1].contains(&p)) {
                continue;
            }
            if f == 0 && !ground_ok(p, seg.base_y) {
                continue;
            }
            // The storey must be clear; the beam line may already hold the
            // eave, and then the column stops under it.
            if !(seg.base_y..top).all(|y| air(Point3D::new(p.x, y, p.y))) {
                continue;
            }
            let reach = if air(Point3D::new(p.x, top, p.y)) { top } else { top - 1 };
            for y in seg.base_y..=reach {
                let at = Point3D::new(p.x, y, p.y);
                match stone.as_mut() {
                    // A ground-floor column stands on a stone foot.
                    Some(stone) if f == 0 && y == seg.base_y => {
                        stone.place_block(editor, at, BlockForm::Block, None, None).await;
                    }
                    _ => match plank.as_mut() {
                        Some(plank) if slim => plank.place_block(editor, at, BlockForm::Fence, None, None).await,
                        _ => log.place_block(editor, at, BlockForm::Block, has_axis.then_some(&y_axis), None).await,
                    },
                }
            }
            if f == 0 {
                // Below the foot, down to the terrain: stone, or more fence.
                let ground = world.get_height_at(p).unwrap_or(seg.base_y);
                let low = (seg.base_y - MAX_FOOT).max(ground);
                for y in (low..seg.base_y).rev() {
                    let at = Point3D::new(p.x, y, p.y);
                    if !air(at) {
                        continue;
                    }
                    if let Some(stone) = stone.as_mut() {
                        stone.place_block(editor, at, BlockForm::Block, None, None).await;
                    } else if let Some(plank) = plank.as_mut().filter(|_| slim) {
                        plank.place_block(editor, at, BlockForm::Fence, None, None).await;
                    }
                }
            }
            standing[f].insert(p);
            placed.push(mark);
        }
        placed.sort_unstable();

        // The tie-beam: the beam line, one out, between the end columns.
        if let (Some(&a), Some(&b)) = (placed.first(), placed.last()) {
            for i in (a + 1).max(0)..b.min(last + 1) {
                if placed.contains(&i) {
                    continue;
                }
                let p = cells[i as usize] + out;
                let at = Point3D::new(p.x, top, p.y);
                if !inside.contains(&p) && air(at) {
                    match plank.as_mut() {
                        Some(plank) if slim => plank.place_block(editor, at, BlockForm::Slab, Some(&top_slab), None).await,
                        _ => log.place_block(editor, at, BlockForm::Block, has_axis.then_some(&beam_axis), None).await,
                    }
                }
            }
        }
    }
}

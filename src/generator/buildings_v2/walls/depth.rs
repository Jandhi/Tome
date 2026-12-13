//! Depth details: timber laid one block outside the walls so a facade is not
//! one flat plane, the way hand-built medieval houses read.
//!
//! - **Beam ends**: at every floor line and top ceiling, the crossbeam runs one
//!   block past each convex corner as a log end (not where that end would
//!   stand a block off another wall of the house).
//! - **Beam-end caps**: a stair on every beam end with air above it, its
//!   slope rising toward the house.
//! - **Corner fences**: above the cap on each floor-line beam end, a fence
//!   column rises beside the corner post to the next beam end (or the roof)
//!   above, like a brace standing outside the corner.
//! - **Ledge**: slabs one block out along each floor line between storeys,
//!   laid in the house's [`LedgePattern`]: straight, an arc rising to the
//!   middle of each wall (optionally with a log-end keystone at its crown),
//!   or straight with a small arch springing beside every post.
//! - **Jetty corbels**: where an upper floor overhangs the one below, upside-
//!   down stairs under the overhang hold it up.
//!
//! Runs once the roof and openings are in and only fills air outside the
//! house, so it never cuts into a roof, a wing or a neighbour.

use crate::util::HashSet;

use crate::generator::materials::{MaterialId, MaterialPlacer, MaterialRole, Placer};
use crate::geometry::{Cardinal, Point2D, Point3D};
use crate::minecraft::BlockForm;
use crate::noise::RNG;

use super::super::frame::Frame;
use super::super::pipeline::BuildCtx;
use super::segments::{segment_cells, WallSegments};
use super::timber::material_supports_axis;

fn state(pairs: &[(&str, &str)]) -> std::collections::HashMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn dir_name(d: Point2D) -> &'static str {
    match (d.x.signum(), d.y.signum()) {
        (1, _) => "east",
        (-1, _) => "west",
        (_, 1) => "south",
        _ => "north",
    }
}

/// The planks of the same wood as a log material (`dark_oak_log` ->
/// `dark_oak_planks`), so fences match the posts they stand beside.
fn planks_of(log: &MaterialId, materials: &crate::util::HashMap<MaterialId, crate::generator::materials::Material>) -> Option<MaterialId> {
    let wood = log.as_str().trim_start_matches("stripped_").trim_end_matches("_log").trim_end_matches("_wood");
    let id = MaterialId::from(format!("{wood}_planks").as_str());
    materials.contains_key(&id).then_some(id)
}

fn cardinal_name(c: Cardinal) -> &'static str {
    match c {
        Cardinal::North => "north",
        Cardinal::South => "south",
        Cardinal::East => "east",
        Cardinal::West => "west",
    }
}

/// How the floor-line ledge runs along a wall. Serialised (house spec) as
/// `straight`, `arc`, `arc_keystone` or `arch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgePattern {
    /// Top slabs in one unbroken line.
    Straight,
    /// Rises in half-block steps from both ends of each wall to its middle
    /// (walls of five blocks or more; shorter ones stay straight).
    Arc,
    /// An arc with a log end, like the corner beam ends, at its crown.
    ArcKeystone,
    /// Straight, with an upside-down stair hugging each post so every bay
    /// springs from its posts like a low arch.
    Arch,
}

impl LedgePattern {
    /// Draw one, evenly weighted.
    pub fn pick(rng: &mut RNG) -> Self {
        const ALL: [LedgePattern; 4] = [LedgePattern::Straight, LedgePattern::Arc, LedgePattern::ArcKeystone, LedgePattern::Arch];
        ALL[rng.rand_i32_range(0, ALL.len() as i32) as usize]
    }
}

/// Place beam ends, floor-line ledges and jetty corbels outside the walls.
pub async fn place_depth_details(ctx: &mut BuildCtx<'_>, frame: &Frame, wall_segs: &WallSegments, ledge: LedgePattern) {
    let editor = &*ctx.editor;
    let data = ctx.data;
    let palette = ctx.palette;
    let rng = &mut *ctx.rng;

    let pillar_id = palette.get_material(MaterialRole::WoodPillar).or_else(|| palette.get_material(MaterialRole::PrimaryWood)).cloned();
    let plank_id = palette.get_material(MaterialRole::PrimaryWood).or_else(|| palette.get_material(MaterialRole::SecondaryWood)).cloned();
    let (Some(pillar_id), Some(plank_id)) = (pillar_id, plank_id) else { return };
    let supports_axis = material_supports_axis(pillar_id.as_str());
    let fence_id = planks_of(&pillar_id, &data.materials).unwrap_or_else(|| plank_id.clone());
    let mut fence_rng = rng.derive();
    let mut fence = MaterialPlacer::new(Placer::new(&data.materials, &mut fence_rng), fence_id);
    let mut log_rng = rng.derive();
    let mut log = MaterialPlacer::new(Placer::new(&data.materials, &mut log_rng), pillar_id);
    let mut plank_rng = rng.derive();
    let mut plank = MaterialPlacer::new(Placer::new(&data.materials, &mut plank_rng), plank_id);

    let inside: Vec<HashSet<Point2D>> = (0..frame.max_floors().max(1))
        .map(|f| frame.filled_points_at_floor(f).into_iter().collect())
        .collect();
    let inside_at = |floor: u32, p: Point2D| inside.get(floor as usize).is_some_and(|s| s.contains(&p));
    let free = |p: Point3D| editor.placed_block(p).map_or(true, |b| b.id.is_air());

    // Beam ends first, so the ledge leaves the corner cells to them. Each
    // remembers the way back to its corner and, on a floor line, how tall
    // the storey above is (the reach of its corner fence).
    let mut beam_ends: Vec<(Point3D, Point2D, Option<i32>)> = Vec::new();
    for seg in &wall_segs.segments {
        let cells = segment_cells(seg);
        if cells.len() < 2 {
            continue;
        }
        let along = cells[1] - cells[0];
        let inward = Point2D::from(seg.facing);
        let axis = if along.x != 0 { "x" } else { "z" };
        let axis_state = state(&[("axis", axis)]);
        let mut lines = vec![(seg.base_y + seg.height as i32, seg.floor, seg.floor, false)];
        if seg.floor > 0 {
            lines.push((seg.base_y - 1, seg.floor - 1, seg.floor, true));
        }
        for &(y, below, above, floor_line) in &lines {
            for (end, dir) in [(cells[0], Point2D::new(-along.x, -along.y)), (*cells.last().unwrap(), along)] {
                let p = end + dir;
                // Skip one that would stand in a nook, a block off another
                // wall of the house: seen from the front it hides that
                // wall's ledge and reads as a gap in it.
                let nook = p + inward + inward;
                if [p, nook].iter().any(|&q| inside_at(below, q) || inside_at(above, q) || inside_at(above + 1, q)) {
                    continue;
                }
                let at = Point3D::new(p.x, y, p.y);
                let reach = floor_line.then_some(seg.height as i32 + 1);
                if free(at) {
                    log.place_block(editor, at, BlockForm::Block, supports_axis.then_some(&axis_state), None).await;
                    beam_ends.push((at, Point2D::new(-dir.x, -dir.y), reach));
                } else if let Some(known) = beam_ends.iter_mut().find(|b| b.0 == at) {
                    // The storey below put this one in at its top line.
                    known.2 = known.2.or(reach);
                }
            }
        }
    }

    // Caps: a stair on every beam end still open above, rising toward the
    // house. Above the cap on a floor line, corner fences run up to the
    // first block over them (the next beam end, or the eave). One that meets
    // nothing within the storey would stand loose, so it is left out.
    for &(at, home, reach) in &beam_ends {
        let above = at + Point3D::new(0, 1, 0);
        if !free(above) {
            continue;
        }
        let cap = state(&[("facing", dir_name(home)), ("half", "bottom")]);
        plank.place_block(editor, above, BlockForm::Stairs, Some(&cap), None).await;
        let Some(reach) = reach else { continue };
        let column: Vec<Point3D> = (2..=reach).map(|k| at + Point3D::new(0, k, 0)).take_while(|&q| free(q)).collect();
        if column.is_empty() || column.len() as i32 == reach - 1 {
            continue;
        }
        for q in column {
            fence.place_block(editor, q, BlockForm::Fence, None, None).await;
        }
    }

    // Ledges and corbels along the floor lines between storeys.
    // A post: an upright log in the wall just above or below the floor line.
    let is_post = |p: Point3D| editor.placed_block(p).is_some_and(|b| {
        let id = b.id.as_str();
        (id.ends_with("_log") || id.ends_with("_wood"))
            && b.state.as_ref().and_then(|s| s.get("axis")).map_or(true, |a| a == "y")
    });
    for seg in wall_segs.segments.iter().filter(|s| s.floor > 0) {
        let y = seg.base_y - 1;
        let out = Point2D::from(seg.facing.opposite());
        let corbel = state(&[("facing", cardinal_name(seg.facing)), ("half", "top")]);
        let cells = segment_cells(seg);
        let last = cells.len().saturating_sub(1);
        let along = if cells.len() >= 2 { cells[1] - cells[0] } else { Point2D::new(1, 0) };
        let posts: Vec<usize> = (0..cells.len())
            .filter(|&i| i == 0 || i == last
                || is_post(Point3D::new(cells[i].x, seg.base_y, cells[i].y))
                || is_post(Point3D::new(cells[i].x, y - 1, cells[i].y)))
            .collect();
        // Offset to the nearest post: (distance, which way the post lies).
        let nearest_post = |i: usize| posts.iter()
            .map(|&k| ((k as i32 - i as i32).abs(), (k as i32 - i as i32).signum()))
            .filter(|&(d, _)| d > 0)
            .min();
        for (i, &cell) in cells.iter().enumerate() {
            if !inside_at(seg.floor - 1, cell) {
                // Jettied: the wall above stands out over air. Corbels at the
                // ends and every other cell.
                let at = Point3D::new(cell.x, y - 1, cell.y);
                if (i % 2 == 0 || i == last) && free(at) {
                    plank.place_block(editor, at, BlockForm::Stairs, Some(&corbel), None).await;
                }
                continue;
            }
            let p = cell + out;
            if inside_at(seg.floor - 1, p) || inside_at(seg.floor, p) {
                continue;
            }
            let at = Point3D::new(p.x, y, p.y);
            if !free(at) {
                continue;
            }
            let toward_post = nearest_post(i).filter(|&(d, _)| d == 1).map(|(_, sign)| {
                Point2D::new(along.x * sign, along.y * sign)
            });
            // Arc levels in half-block steps: 0 = top slab a block down,
            // 1 = bottom slab, 2 = top slab (the straight ledge's height).
            let arcs = matches!(ledge, LedgePattern::Arc | LedgePattern::ArcKeystone) && last >= 4;
            let level = if arcs {
                (2.0 * (std::f64::consts::PI * i as f64 / last as f64).sin()).round() as i32
            } else {
                2
            };
            let crown = 2 * i == last || 2 * i == last + 1 || 2 * i + 1 == last;
            if ledge == LedgePattern::ArcKeystone && arcs && crown {
                // Keystone: a log end pointing out of the wall.
                let axis = if out.x != 0 { "x" } else { "z" };
                log.place_block(editor, at, BlockForm::Block, supports_axis.then_some(&state(&[("axis", axis)])), None).await;
                continue;
            }
            if ledge == LedgePattern::Arch {
                if let Some(dir) = toward_post {
                    let spring = state(&[("facing", dir_name(dir)), ("half", "top")]);
                    plank.place_block(editor, at, BlockForm::Stairs, Some(&spring), None).await;
                    continue;
                }
            }
            let (q, kind) = match level {
                0 => (Point3D::new(p.x, y - 1, p.y), "top"),
                1 => (at, "bottom"),
                _ => (at, "top"),
            };
            if free(q) {
                plank.place_block(editor, q, BlockForm::Slab, Some(&state(&[("type", kind)])), None).await;
            }
        }
    }
}

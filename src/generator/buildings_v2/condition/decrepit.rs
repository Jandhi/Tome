//! Decrepit houses: small, local damage on a house still lived in. Roof holes
//! of 1-3 columns (likelier at the eaves and roof joints), broken window
//! panes and the odd open shutter, a few knocked-out or rotten wall blocks,
//! and the overgrowth (cobwebs, vines, grass at the wall foot).
//!
//! Only blocks change: the room, floor and stair plans stay as built, so the
//! building invariants and the NPC anchors hold. Nothing opens over a stair,
//! a bed or a ladder, and no wall block next to a floor, ceiling or door goes.

use crate::editor::Editor;
use crate::generator::materials::MaterialRole;
use crate::geometry::{Point2D, Point3D};
use crate::minecraft::{Block, BlockForm};
use crate::noise::RNG;
use crate::util::{HashMap, HashSet};

use super::overgrowth;
use super::{is_air, wetness, DamageStats, HouseParts, Materials};
use crate::generator::buildings_v2::pipeline::BuildCtx;
use crate::generator::buildings_v2::walls::{segment_cells, OpeningKind, WeatheringScore};

/// Chance (in 100) a roof column next to a hole, and an eave column, is
/// worn down a shape.
const HOLE_EDGE_DECAY: i32 = 75;
const EAVE_DECAY: i32 = 20;
/// Most roof holes a house gets, and roof columns per extra hole.
const MAX_ROOF_HOLES: usize = 6;
/// How much overgrowth (cobwebs, vines, wall-foot plants) a decrepit house
/// gets, as a rate on the shared helpers.
const OVERGROWTH: f32 = 1.6;
const COLUMNS_PER_HOLE: usize = 30;

/// Damage a finished decrepit house. `scores` are its weathering scores
/// (vines follow the wet ones).
pub async fn damage(ctx: &mut BuildCtx<'_>, parts: &HouseParts<'_>, scores: &[WeatheringScore]) -> DamageStats {
    let mut stats = DamageStats::default();
    let editor: &Editor = &*ctx.editor;
    let rng: &mut RNG = &mut *ctx.rng;
    let keep_out = parts.keep_out_columns(editor);

    let tops = roof_tops(editor, parts.roof_cells);
    let (holes, blocks, hole_cols) = roof_holes(editor, parts, &keep_out, rng).await;
    stats.roof_holes = holes;
    stats.roof_blocks = blocks;
    stats.decayed = worn_roof(editor, parts, &tops, &hole_cols, &keep_out, &Materials::new(&ctx.data.materials), rng).await;
    let (panes, shutter_windows) = broken_windows(editor, parts, rng).await;
    stats.panes_broken = panes;
    let trapdoor = ctx.palette.get_block(MaterialRole::PrimaryWood, &BlockForm::Trapdoor, &ctx.data.materials, rng).cloned();
    if let Some(trapdoor) = trapdoor {
        stats.shutters = shutters(editor, parts, &shutter_windows, &trapdoor, rng).await;
    }
    stats.wall_holes = wall_holes(editor, parts, rng).await;

    stats.cobwebs = overgrowth::cobwebs(editor, parts, &keep_out, rng, OVERGROWTH).await;
    stats.vines = overgrowth::vines(editor, parts, &wetness(scores), rng, OVERGROWTH).await;
    stats.plants = overgrowth::wall_foot_plants(editor, parts, rng, OVERGROWTH).await;
    stats
}

/// The top roof block of every roof column.
pub(super) fn roof_tops(editor: &Editor, roof_cells: &[Point3D]) -> HashMap<Point2D, i32> {
    let mut tops: HashMap<Point2D, i32> = HashMap::default();
    for &p in roof_cells {
        if is_air(editor, p) {
            continue;
        }
        let t = tops.entry(Point2D::new(p.x, p.z)).or_insert(p.y);
        *t = (*t).max(p.y);
    }
    tops
}

/// 1 to 6 holes of 1-4 roof columns: every roof block in the column goes,
/// so it shows sky. Weighted towards the eaves (low columns) and joints
/// (lower than a neighbour on both axes: valleys and hips). Never over a
/// wall (gables), a kept-out column, a chimney, or under something standing
/// on the roof (a terrace's furniture). Returns (holes, blocks removed, the
/// hole columns).
async fn roof_holes(editor: &Editor, parts: &HouseParts<'_>, keep_out: &HashSet<Point2D>, rng: &mut RNG) -> (u32, u32, HashSet<Point2D>) {
    let tops = roof_tops(editor, parts.roof_cells);
    if tops.is_empty() {
        return (0, 0, HashSet::default());
    }
    let walls = parts.wall_columns();
    let (lo, hi) = tops.values().fold((i32::MAX, i32::MIN), |(a, b), &t| (a.min(t), b.max(t)));
    let span = (hi - lo).max(1) as f32;
    let top_at = |c: Point2D| tops.get(&c).copied();
    let nb = |c: Point2D, dx: i32, dz: i32| top_at(Point2D::new(c.x + dx, c.y + dz));
    let mut candidates: Vec<(Point2D, f32)> = Vec::new();
    let mut cols: Vec<Point2D> = tops.keys().copied().collect();
    cols.sort_by_key(|c| (c.x, c.y));
    for &c in &cols {
        let t = tops[&c];
        if walls.contains(&c) || keep_out.contains(&c) || !is_air(editor, Point3D::new(c.x, t + 1, c.y)) {
            continue;
        }
        let ns = [nb(c, 1, 0), nb(c, -1, 0), nb(c, 0, 1), nb(c, 0, -1)];
        // A chimney stands above every neighbour.
        if ns.iter().flatten().all(|&n| t > n + 1) && ns.iter().any(Option::is_some) {
            continue;
        }
        let higher = |a: Option<i32>, b: Option<i32>| a.is_some_and(|n| n > t) || b.is_some_and(|n| n > t);
        let joint = higher(ns[0], ns[1]) && higher(ns[2], ns[3]);
        let low = 1.0 - (t - lo) as f32 / span;
        candidates.push((c, 1.0 + 3.0 * low * low + if joint { 2.0 } else { 0.0 }));
    }
    let want = (1 + candidates.len() / COLUMNS_PER_HOLE + rng.rand_i32(2) as usize).min(MAX_ROOF_HOLES);
    let mut taken: HashSet<Point2D> = HashSet::default();
    let mut holes = 0;
    let mut removed = 0;
    let mut roof_by_col: HashMap<(i32, i32), Vec<Point3D>> = HashMap::default();
    for &p in parts.roof_cells {
        roof_by_col.entry((p.x, p.z)).or_default().push(p);
    }
    for _ in 0..want {
        let open: Vec<(Point2D, f32)> = candidates
            .iter()
            .copied()
            .filter(|(c, _)| !taken.iter().any(|t| (t.x - c.x).abs().max((t.y - c.y).abs()) <= 2))
            .collect();
        if open.is_empty() {
            break;
        }
        let seed = *rng.choose_weighted_vec(&open);
        let size = 1 + rng.rand_i32(4) as usize;
        let mut hole = vec![seed];
        for _ in 1..size {
            let last = *hole.last().unwrap();
            let next = [Point2D::new(1, 0), Point2D::new(-1, 0), Point2D::new(0, 1), Point2D::new(0, -1)]
                .iter()
                .map(|d| last + *d)
                .find(|n| !hole.contains(n) && open.iter().any(|(c, _)| c == n) && (tops[n] - tops[&last]).abs() <= 1);
            match next {
                Some(n) => hole.push(n),
                None => break,
            }
        }
        for c in &hole {
            for &p in roof_by_col.get(&(c.x, c.y)).into_iter().flatten() {
                if !is_air(editor, p) {
                    editor.place_block_forced(&Block::from_id("minecraft:air".into()), p).await;
                    removed += 1;
                }
            }
            taken.insert(*c);
        }
        holes += 1;
    }
    (holes, removed, taken)
}

/// Roof surface worn down a shape (block to stairs, stairs to slab, slab
/// gone): around every hole (half of the columns next to it) and here and
/// there along the eaves. Kept-out columns stay whole. Returns how many.
async fn worn_roof(
    editor: &Editor,
    parts: &HouseParts<'_>,
    tops: &HashMap<Point2D, i32>,
    holes: &HashSet<Point2D>,
    keep_out: &HashSet<Point2D>,
    materials: &Materials<'_>,
    rng: &mut RNG,
) -> u32 {
    let walls = parts.wall_columns();
    let lo = tops.values().copied().min().unwrap_or(0);
    let mut cols: Vec<Point2D> = tops.keys().copied().collect();
    cols.sort_by_key(|c| (c.x, c.y));
    let mut n = 0;
    for c in cols {
        if holes.contains(&c) || keep_out.contains(&c) || walls.contains(&c) {
            continue;
        }
        let by_hole = holes.iter().any(|h| (h.x - c.x).abs().max((h.y - c.y).abs()) == 1);
        let chance = if by_hole { HOLE_EDGE_DECAY } else if tops[&c] == lo { EAVE_DECAY } else { 0 };
        if rng.rand_i32(100) >= chance {
            continue;
        }
        let p = Point3D::new(c.x, tops[&c], c.y);
        let Some(block) = editor.placed_block(p) else { continue };
        let worn = super::decay_shape(&block, materials, super::ruin::uphill(tops, p), rng);
        if worn.as_ref() == Some(&block) {
            continue;
        }
        let air = Block::from_id("minecraft:air".into());
        editor.place_block_forced(worn.as_ref().unwrap_or(&air), p).await;
        n += 1;
    }
    n
}

/// Break some glass windows: three in ten lose every pane, about a third
/// lose some. Returns (panes broken, glass windows (segment, opening) for
/// shutters).
async fn broken_windows(editor: &Editor, parts: &HouseParts<'_>, rng: &mut RNG) -> (u32, Vec<(usize, usize)>) {
    let mut broken = 0;
    let mut glass_windows = Vec::new();
    for (si, seg) in parts.walls.segments.iter().enumerate() {
        let cells = segment_cells(seg);
        for (oi, o) in seg.openings.iter().enumerate() {
            if !matches!(o.kind, OpeningKind::Window(_)) {
                continue;
            }
            let panes: Vec<Point3D> = (o.offset..o.offset + o.width)
                .filter_map(|i| cells.get(i as usize))
                .flat_map(|c| (0..o.height).map(move |dy| Point3D::new(c.x, seg.base_y + (o.y_offset + dy) as i32, c.y)))
                .filter(|&p| editor.placed_block(p).is_some_and(|b| b.id.as_str().contains("glass_pane")))
                .collect();
            if panes.is_empty() {
                continue;
            }
            glass_windows.push((si, oi));
            let r = rng.rand_i32(100);
            for p in panes {
                let go = if r < 30 { true } else if r < 65 { rng.rand_i32(100) < 50 } else { false };
                if go {
                    editor.place_block_forced(&Block::from_id("minecraft:air".into()), p).await;
                    broken += 1;
                }
            }
        }
    }
    (broken, glass_windows)
}

/// One glass window in three gets a shutter swung open: a trapdoor flat on the
/// outside face beside it, over the window's rows. Returns how many.
async fn shutters(editor: &Editor, parts: &HouseParts<'_>, windows: &[(usize, usize)], trapdoor: &crate::minecraft::BlockID, rng: &mut RNG) -> u32 {
    let mut n = 0;
    for &(si, oi) in windows {
        if rng.rand_i32(3) != 0 {
            continue;
        }
        let seg = &parts.walls.segments[si];
        let o = &seg.openings[oi];
        let cells = segment_cells(seg);
        let side = if rng.rand_i32(2) == 0 { o.offset as i64 - 1 } else { (o.offset + o.width) as i64 };
        let Some(&c) = (side >= 0).then(|| cells.get(side as usize)).flatten() else { continue };
        let out = c - Point2D::from(seg.facing);
        let rows: Vec<Point3D> = (0..o.height).map(|dy| Point3D::new(out.x, seg.base_y + (o.y_offset + dy) as i32, out.y)).collect();
        if !rows.iter().all(|&p| is_air(editor, p)) {
            continue;
        }
        // An open trapdoor lies on the side opposite its facing: against the
        // wall, which is inward.
        let state = std::collections::HashMap::from([
            ("facing".to_string(), (-seg.facing).to_string()),
            ("open".to_string(), "true".to_string()),
            ("half".to_string(), "bottom".to_string()),
        ]);
        for p in rows {
            editor.place_block_forced(&Block::new(trapdoor.clone(), Some(state.clone()), None), p).await;
        }
        n += 1;
    }
    n
}

/// 4 to 7 single wall-fill blocks knocked out (or, in wood, rotted to a top
/// slab): never in a storey's floor or ceiling row, within a cell of a door,
/// in an opening, or in the frame. Returns how many.
async fn wall_holes(editor: &Editor, parts: &HouseParts<'_>, rng: &mut RNG) -> u32 {
    let fill: HashSet<Point3D> = parts.wall_fill.iter().copied().collect();
    let frame: HashSet<Point3D> = parts.frame_cells.iter().copied().collect();
    let mut candidates: Vec<Point3D> = Vec::new();
    for seg in &parts.walls.segments {
        let cells = segment_cells(seg);
        for (idx, c) in cells.iter().enumerate() {
            let idx = idx as i64;
            let near_door = seg.openings.iter().any(|o| {
                matches!(o.kind, OpeningKind::Door(_)) && idx >= o.offset as i64 - 1 && idx <= (o.offset + o.width) as i64
            });
            if near_door {
                continue;
            }
            for ry in 1..seg.height as i32 - 1 {
                let in_opening = seg.openings.iter().any(|o| {
                    idx >= o.offset as i64 && idx < (o.offset + o.width) as i64 && ry >= o.y_offset as i32 && ry < (o.y_offset + o.height) as i32
                });
                let p = Point3D::new(c.x, seg.base_y + ry, c.y);
                if !in_opening && fill.contains(&p) && !frame.contains(&p) && !is_air(editor, p) {
                    candidates.push(p);
                }
            }
        }
    }
    candidates.sort_by_key(|p| (p.x, p.y, p.z));
    candidates.dedup();
    rng.shuffle(&mut candidates);
    let want = 4 + rng.rand_i32(4) as usize;
    let mut n = 0;
    for p in candidates.into_iter().take(want) {
        let Some(block) = editor.placed_block(p) else { continue };
        let name = block.id.as_str().to_string();
        let rotten = name.ends_with("_planks") && rng.rand_i32(2) == 0;
        let replacement = if rotten {
            crate::minecraft::string_to_block(&format!("{}[type=top]", name.replace("_planks", "_slab"))).unwrap_or_else(|| Block::from_id("minecraft:air".into()))
        } else {
            Block::from_id("minecraft:air".into())
        };
        editor.place_block_forced(&replacement, p).await;
        n += 1;
    }
    n
}

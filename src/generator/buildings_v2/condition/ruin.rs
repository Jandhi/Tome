//! Ruins: a finished house sliced from the top by a noise cut surface. One
//! severity per ruin drives every step, so it reads as one state: low
//! severity is a roof caved in at patches, middle a roofless shell with
//! ragged walls, high walls down to the ground floor in places.
//!
//! 1. **Cut surface.** Per column `cut = top - depth`, `depth = severity x
//!    height x (CUT_BASE + CUT_NOISE x n + CUT_TILT x tilt)`: `n` low-frequency
//!    noise, `tilt` the column's place along a rolled direction (the house
//!    falls one way). Every house block above the cut goes.
//! 2. **Silhouette.** Wall columns get a small bonus, frame posts and corners
//!    a big one (posts and gable peaks stand up). The map is smoothed so no
//!    lone spike or pit survives (posts excepted); finer 3D noise then bites
//!    1-2 blocks just under the cut.
//! 3. **Wall cuts.** V and U notches from the cut down, likeliest over
//!    openings and mid-run between posts; openings widened (lintels gone,
//!    jambs bitten); in heavy ruins, breaches down to the ground floor (posts
//!    and corners left standing, rubble falling to the tilt side); the odd 1-2
//!    block hole mid-wall. Every bigger hole reaches the top or an opening.
//! 4. **Contents.** Lights, beds, chests, carpets and glass go, most doors,
//!    and most furniture (a few pieces stay, some missing a block).
//! 5. **Rubble.** A share of the removed structure falls onto the highest
//!    surviving surface below, inside the plot: its own slab or stair,
//!    cobblestone or gravel, piling at most two high.
//! 6. **Support.** Flood fill from the ground through what's left; anything
//!    unconnected goes, and anything that needs a block under it (or behind
//!    it) and lost it.
//!
//! The house below its ground floor (foundation, cellar, veranda deck) is
//! never touched.

use noise::{NoiseFn, Perlin};

use crate::editor::Editor;
use crate::geometry::{Cardinal, Point2D, Point3D};
use crate::minecraft::{Block, BlockForm, BlockID};
use crate::noise::RNG;
use crate::util::{HashMap, HashSet};

use super::{hash01, is_air, DamageStats, HouseParts, Materials};
use crate::generator::buildings_v2::pipeline::BuildCtx;
use crate::generator::buildings_v2::walls::segment_cells;

/// Severity is rolled in `SEVERITY_MIN..=1`.
const SEVERITY_MIN: f32 = 0.15;
/// The cut depth's parts (times severity x height): a floor, the noise, and
/// the tilt (signed, `-1..=1` across the house).
const CUT_BASE: f32 = 0.3;
const CUT_NOISE: f32 = 0.7;
const CUT_TILT: f32 = 0.3;
const CUT_FREQ: f64 = 1.0 / 7.0;
/// Cut bonus (blocks) of wall columns, and of posts and corners (plus up to
/// `POST_BONUS_NOISE` more by noise).
const WALL_BONUS: f32 = 1.5;
const POST_BONUS: f32 = 3.0;
const POST_BONUS_NOISE: f32 = 2.0;
/// Frame cells a column needs to count as a post.
const POST_CELLS: usize = 3;
/// Bites under the cut: 3D noise frequency, and the noise a cell needs at the
/// cut and one below it.
const BITE_FREQ: f64 = 1.0 / 2.5;
const BITE_TOP: f64 = 0.15;
const BITE_SECOND: f64 = 0.45;
/// Breaches from this severity up (a second one above `BREACH_TWO`).
const BREACH_FROM: f32 = 0.65;
const BREACH_TWO: f32 = 0.85;
/// Blocks of cut bonus for the slowest-eroding material (stone): a block's
/// cut rises by this times `1 - erosion`.
const HARD_BONUS: f32 = 3.0;
/// The roof's extra rot: its cut drops by this share of severity x height.
const ROOF_ROT: f32 = 0.4;
/// Chance (in 100) a block on the cut's rim is worn down a shape, in the
/// roof and elsewhere.
const RIM_DECAY_ROOF: i32 = 50;
const RIM_DECAY_WALL: i32 = 20;
/// Share of the removed structure that falls as rubble, and the tallest pile.
const RUBBLE_SHARE: i32 = 20;
const PILE_MAX: u32 = 2;
/// Share (in 100) of furniture pieces left standing, and of those, missing
/// a block.
const FURNITURE_KEPT: i32 = 30;
const FURNITURE_BROKEN: i32 = 50;
/// Share (in 100) of doors that rot away.
const DOOR_GONE: i32 = 60;

/// What a ruin's collapse left, for the weathering and plants after it.
#[derive(Debug, Clone, Default)]
pub struct RuinCut {
    pub severity: f32,
    /// The top surviving block of every column that lost blocks: now under
    /// open sky (rained on).
    pub open: Vec<Point3D>,
    /// Rubble placed.
    pub rubble: Vec<Point3D>,
}

pub(super) fn rand01(rng: &mut RNG) -> f32 {
    rng.rand_i32(100_000) as f32 / 100_000.0
}

pub(super) fn name(id: &BlockID) -> &str {
    id.as_str().trim_start_matches("minecraft:")
}

pub(super) fn is_light(id: &BlockID) -> bool {
    let n = name(id);
    ["torch", "lantern", "candle", "campfire", "glowstone", "shroomlight", "end_rod", "redstone_lamp", "froglight"]
        .iter()
        .any(|k| n.contains(k))
}

/// Furniture that never survives a ruin: looted, rotted or burnt out.
fn always_goes(id: &BlockID) -> bool {
    let n = name(id);
    id.is_bed()
        || is_light(id)
        || ["chest", "carpet", "banner", "painting", "flower_pot", "potted_", "cake", "item_frame", "shelf", "lectern", "brewing", "bell"]
            .iter()
            .any(|k| n.contains(k))
}

pub(super) fn is_glass(id: &BlockID) -> bool {
    name(id).contains("glass")
}

/// Blocks that pop off without a block under them.
fn needs_floor(id: &BlockID) -> bool {
    let n = name(id);
    (n.contains("torch") && !n.contains("wall_"))
        || n.contains("carpet")
        || n.contains("pressure_plate")
        || n.ends_with("_door")
        || n.contains("flower_pot")
        || n.starts_with("potted_")
        || n.contains("candle")
        || n.contains("sapling")
        || n == "short_grass"
        || n == "fern"
        || n.contains("rail")
        || (n.ends_with("_banner") && !n.contains("wall_"))
        || (n.ends_with("_sign") && !n.contains("wall_") && !n.contains("hanging"))
}

/// The block a wall-mounted block (wall torch, banner, sign, ladder) hangs
/// on: the one behind its facing.
fn hangs_on(block: &Block, p: Point3D) -> Option<Point3D> {
    let n = name(&block.id);
    if !(n.contains("wall_") || n == "ladder") {
        return None;
    }
    let facing = block.state.as_ref()?.get("facing")?;
    let f = Cardinal::from_string(facing)?;
    Some(p - Point3D::from(f))
}

/// The side a roof cell's slope rises towards (its stair's back), from the
/// roof's top heights: the neighbouring column whose roof is highest.
pub(super) fn uphill(roof_top: &HashMap<Point2D, i32>, p: Point3D) -> Option<Cardinal> {
    let here = roof_top.get(&Point2D::new(p.x, p.z)).copied()?;
    [Cardinal::North, Cardinal::East, Cardinal::South, Cardinal::West]
        .into_iter()
        .filter_map(|d| {
            let n = Point2D::new(p.x, p.z) + Point2D::from(d);
            roof_top.get(&n).filter(|&&t| t > here).map(|&t| (t, d))
        })
        .max_by_key(|&(t, d)| (t, d as u8))
        .map(|(_, d)| d)
}

/// Collapse a finished house. Draws from `ctx.rng` (the house's `condition`
/// stream).
pub async fn collapse(ctx: &mut BuildCtx<'_>, parts: &HouseParts<'_>) -> (DamageStats, RuinCut) {
    let mut stats = DamageStats::default();
    let editor: &Editor = &*ctx.editor;
    let materials = &ctx.data.materials;
    let rng: &mut RNG = &mut *ctx.rng;
    let severity = SEVERITY_MIN + (1.0 - SEVERITY_MIN) * rand01(rng);
    stats.severity = severity;
    let seed = rng.next_i64() as u32;
    let noise = Perlin::new(seed);
    let bite_noise = Perlin::new(seed.wrapping_add(1));

    let frame = parts.frame;
    let floor0 = frame.floor_y(0);
    let fb = parts.footprint.bounds();
    // The house and its roof's overhang.
    let extent = crate::geometry::Rect2D::from_points(fb.min() - Point2D::new(2, 2), fb.max() + Point2D::new(2, 2));
    let mut out = RuinCut { severity, ..Default::default() };

    // Every house block from the ground floor's first row up.
    let mut cells: Vec<Point3D> = parts
        .house_cells
        .iter()
        .copied()
        .filter(|p| p.y >= floor0 && extent.contains(Point2D::new(p.x, p.z)) && !is_air(editor, *p))
        .collect();
    cells.sort_by_key(|p| (p.x, p.y, p.z));
    cells.dedup();
    let Some(top) = cells.iter().map(|p| p.y).max() else { return (stats, out) };
    let height = (top - floor0 + 1) as f32;
    let mut columns: Vec<Point2D> = cells.iter().map(|p| Point2D::new(p.x, p.z)).collect();
    columns.sort_by_key(|c| (c.x, c.y));
    columns.dedup();

    // Posts (frame columns with a vertical run) and corners stand longest.
    let mut frame_count: HashMap<Point2D, usize> = HashMap::default();
    for p in parts.frame_cells {
        *frame_count.entry(Point2D::new(p.x, p.z)).or_insert(0) += 1;
    }
    let inside = |c: Point2D| parts.footprint.contains(c);
    let corner = |c: Point2D| {
        inside(c) && (!inside(c + Point2D::new(1, 0)) || !inside(c + Point2D::new(-1, 0))) && (!inside(c + Point2D::new(0, 1)) || !inside(c + Point2D::new(0, -1)))
    };
    let posts: HashSet<Point2D> = columns
        .iter()
        .copied()
        .filter(|c| corner(*c) || frame_count.get(c).is_some_and(|&n| n >= POST_CELLS))
        .collect();
    let walls = parts.wall_columns();

    // 1. The cut surface.
    let angle = rand01(rng) * std::f32::consts::TAU;
    let (dx, dz) = (angle.cos(), angle.sin());
    let (cx, cz) = (fb.min().x as f32 + fb.size.x as f32 / 2.0, fb.min().y as f32 + fb.size.y as f32 / 2.0);
    let half = (fb.size.x.max(fb.size.y) as f32 / 2.0).max(1.0);
    let n2 = |c: Point2D, off: f64| ((noise.get([c.x as f64 * CUT_FREQ + off, c.y as f64 * CUT_FREQ - off]) as f32) * 0.8 + 0.5).clamp(0.0, 1.0);
    let mut cut: HashMap<Point2D, i32> = HashMap::default();
    for &c in &columns {
        let tilt = (((c.x as f32 - cx) * dx + (c.y as f32 - cz) * dz) / half).clamp(-1.0, 1.0);
        let depth = height * severity * (CUT_BASE + CUT_NOISE * n2(c, 0.0) + CUT_TILT * tilt);
        let bonus = if walls.contains(&c) { WALL_BONUS } else { 0.0 };
        cut.insert(c, (top as f32 - depth + bonus).floor() as i32);
    }
    // 2. Smooth away lone spikes and pits (posts take no part), then raise
    // the posts.
    for _ in 0..2 {
        let snapshot = cut.clone();
        for &c in columns.iter().filter(|c| !posts.contains(c)) {
            let ns: Vec<i32> = [Point2D::new(1, 0), Point2D::new(-1, 0), Point2D::new(0, 1), Point2D::new(0, -1)]
                .iter()
                .filter_map(|d| {
                    let n = c + *d;
                    (!posts.contains(&n)).then(|| snapshot.get(&n).copied()).flatten()
                })
                .collect();
            if ns.len() < 2 {
                continue;
            }
            let (lo, hi) = (*ns.iter().min().unwrap(), *ns.iter().max().unwrap());
            let v = snapshot[&c].clamp(lo, hi);
            cut.insert(c, v);
        }
    }
    for &c in &posts {
        let bonus = POST_BONUS + POST_BONUS_NOISE * n2(c, 31.7);
        if let Some(v) = cut.get_mut(&c) {
            *v += bonus.round() as i32;
        }
    }

    // 3. Wall cuts.
    let mut extra: HashSet<Point3D> = HashSet::default();
    let mut breach_fall: HashMap<Point2D, Point2D> = HashMap::default();
    for seg in &parts.walls.segments {
        let seg_cells = segment_cells(seg);
        let len = seg_cells.len();
        if len < 4 {
            continue;
        }
        let seg_top = seg.base_y + (seg.height + seg.knee) as i32 - 1;
        let mid_cut = cut.get(&seg_cells[len / 2]).copied().unwrap_or(top);
        if mid_cut < seg.base_y {
            continue; // this storey is already gone
        }
        // Notch centres: over openings, mid-run between posts, anywhere.
        let mut anchors = vec![0usize];
        anchors.extend((1..len - 1).filter(|&i| posts.contains(&seg_cells[i])));
        anchors.push(len - 1);
        let mut centres: Vec<(usize, f32)> = (1..len - 1).map(|i| (i, 0.3)).collect();
        for w in anchors.windows(2) {
            if w[1] - w[0] >= 3 {
                centres.push(((w[0] + w[1]) / 2, 2.0));
            }
        }
        for o in &seg.openings {
            centres.push(((o.offset + o.width / 2) as usize, 3.0));
        }
        centres.retain(|(i, _)| *i < len);
        let want = ((len as f32 / 7.0) * (0.5 + severity) + rand01(rng) - 0.5).round().clamp(0.0, 3.0) as usize;
        let mut chosen: Vec<usize> = Vec::new();
        for _ in 0..want {
            let open: Vec<(usize, f32)> = centres.iter().copied().filter(|(i, _)| chosen.iter().all(|c| c.abs_diff(*i) > 3)).collect();
            if open.is_empty() {
                break;
            }
            chosen.push(*rng.choose_weighted_vec(&open));
        }
        for &centre in &chosen {
            let centre_cut = cut.get(&seg_cells[centre]).copied().unwrap_or(top);
            let d = ((1.5 + 3.5 * severity) * (0.6 + 0.6 * rand01(rng))).round().max(2.0);
            let w = (d * (0.5 + 0.5 * rand01(rng))).max(1.0);
            let u_shape = rng.rand_i32(10) < 4;
            if centre_cut - (d as i32) > seg_top {
                continue; // the notch wouldn't reach this wall
            }
            stats.notches += 1;
            let reach = w.ceil() as i64;
            for o in -reach..=reach {
                let i = centre as i64 + o;
                if i < 0 || i >= len as i64 {
                    continue;
                }
                let col = seg_cells[i as usize];
                if posts.contains(&col) {
                    continue;
                }
                let t = o.unsigned_abs() as f32 / (w + 0.5);
                let lower = if u_shape { d * (1.0 - t.powi(4)) } else { d * (1.0 - t) };
                if lower < 0.5 {
                    continue;
                }
                let v = ((centre_cut as f32 - lower).round() as i32).max(floor0.max(seg.base_y));
                if let Some(c) = cut.get_mut(&col) {
                    *c = (*c).min(v);
                }
            }
        }
        // Openings widened: lintels gone, jambs bitten.
        for o in &seg.openings {
            let (first, last) = (o.offset as i64, (o.offset + o.width) as i64 - 1);
            let lintel_y = seg.base_y + (o.y_offset + o.height) as i32;
            let still_there = (first..=last).all(|i| seg_cells.get(i as usize).is_some_and(|c| cut.get(c).is_some_and(|&v| v >= lintel_y - 1)));
            if !still_there {
                continue;
            }
            if rand01(rng) < 0.35 + 0.45 * severity {
                for i in first..=last {
                    if let Some(&c) = seg_cells.get(i as usize) {
                        if !posts.contains(&c) {
                            extra.insert(Point3D::new(c.x, lintel_y, c.y));
                        }
                    }
                }
            }
            if rng.rand_i32(2) == 0 {
                let side = if rng.rand_i32(2) == 0 { first - 1 } else { last + 1 };
                if let Some(&c) = (side >= 0).then(|| seg_cells.get(side as usize)).flatten() {
                    if !posts.contains(&c) {
                        let rows = 1 + rng.rand_i32(2);
                        let start = rng.rand_i32(o.height.max(1) as i32);
                        for r in start..(start + rows).min(o.height as i32) {
                            extra.insert(Point3D::new(c.x, seg.base_y + o.y_offset as i32 + r, c.y));
                        }
                    }
                }
            }
        }
    }

    // Breaches: a stretch of a ground-floor wall down to its first row,
    // likelier on the side the ruin falls towards.
    if severity > BREACH_FROM {
        let count = 1 + usize::from(severity > BREACH_TWO);
        let walls_g: Vec<(usize, f32)> = parts
            .walls
            .segments
            .iter()
            .enumerate()
            .filter(|(_, s)| s.floor == 0 && segment_cells(s).len() >= 6)
            .map(|(i, s)| {
                let out: Point2D = (-s.facing).into();
                (i, 1.0 + 2.0 * (out.x as f32 * dx + out.y as f32 * dz).max(0.0))
            })
            .collect();
        let mut used: Vec<usize> = Vec::new();
        for _ in 0..count {
            let open: Vec<(usize, f32)> = walls_g.iter().copied().filter(|(i, _)| !used.contains(i)).collect();
            if open.is_empty() {
                break;
            }
            let si = *rng.choose_weighted_vec(&open);
            used.push(si);
            let seg = &parts.walls.segments[si];
            let seg_cells = segment_cells(seg);
            let len = seg_cells.len() as i64;
            let outward: Point2D = (-seg.facing).into();
            let falls_out = outward.x as f32 * dx + outward.y as f32 * dz >= 0.0;
            let fall = if falls_out { outward } else { -outward };
            let centre = 2 + rng.rand_i32((len - 4).max(1) as i32) as i64;
            let hw = 1 + rng.rand_i32(2) as i64;
            stats.breaches += 1;
            for o in -(hw + 3)..=(hw + 3) {
                let i = centre + o;
                if i < 0 || i >= len {
                    continue;
                }
                let col = seg_cells[i as usize];
                if posts.contains(&col) {
                    continue;
                }
                let slope = ((o.abs() - hw).max(0) as f32 * 1.6).round() as i32;
                let ragged = rng.rand_i32(2);
                let v = floor0 + ragged + slope;
                if let Some(c) = cut.get_mut(&col) {
                    if v < *c {
                        *c = v;
                        breach_fall.insert(col, fall);
                    }
                }
            }
        }
    }

    // Small holes mid-wall, well under the cut.
    let fill: Vec<Point3D> = parts.wall_fill.iter().copied().filter(|p| !is_air(editor, *p)).collect();
    if severity > 0.3 && !fill.is_empty() {
        for _ in 0..rng.rand_i32(3) {
            let p = fill[rng.rand_i32(fill.len() as i32) as usize];
            let c = Point2D::new(p.x, p.z);
            if posts.contains(&c) || p.y <= floor0 || cut.get(&c).map_or(true, |&v| p.y >= v - 2) {
                continue;
            }
            extra.insert(p);
            if rng.rand_i32(2) == 0 {
                extra.insert(p + Point3D::new(0, 1, 0));
            }
        }
    }

    // Everything above the cut, plus bites just under it. Each block's own
    // cut sits higher the slower its material erodes (`data/conditions.yaml`:
    // timber rots first, stone stands longest). The roof falls with its
    // rotting timbers whatever its tiles are: no hardness, and a deeper cut.
    let lookup = Materials::new(materials);
    let roof: HashSet<Point3D> = parts.roof_cells.iter().copied().collect();
    let roof_rot = height * severity * ROOF_ROT;
    let block_cut = |p: Point3D| -> i32 {
        let c = Point2D::new(p.x, p.z);
        if roof.contains(&p) {
            return (cut[&c] as f32 - roof_rot).round() as i32;
        }
        let erosion = editor.placed_block(p).map_or(ctx.data.conditions.erosion_default, |b| ctx.data.conditions.erosion(&b.id, &lookup));
        (cut[&c] as f32 + HARD_BONUS * (1.0 - erosion)).round() as i32
    };
    let mut removed: HashSet<Point3D> = HashSet::default();
    let alive: HashSet<Point3D> = cells.iter().copied().collect();
    let mut rim: Vec<Point3D> = Vec::new();
    for &p in &cells {
        let c = Point2D::new(p.x, p.z);
        let v = block_cut(p).max(floor0);
        if p.y > v {
            removed.insert(p);
            continue;
        }
        let bite = |y: i32| bite_noise.get([p.x as f64 * BITE_FREQ, y as f64 * BITE_FREQ, p.z as f64 * BITE_FREQ]);
        if p.y > floor0 && p.y == v && bite(p.y) > BITE_TOP && (!posts.contains(&c) || hash01(seed, p.x, p.y, p.z) < 0.5) {
            removed.insert(p);
        } else if p.y > floor0 && p.y == v - 1 && bite(p.y + 1) > BITE_TOP && bite(p.y) > BITE_SECOND && !posts.contains(&c) {
            removed.insert(p);
        } else if p.y > floor0 && p.y >= v - 1 {
            rim.push(p);
        }
    }
    // The rim worn down a shape: blocks to stairs, stairs to slabs, slabs
    // gone. Roofs most (their stairs turned with the slope), walls a little.
    let mut roof_top: HashMap<Point2D, i32> = HashMap::default();
    for p in parts.roof_cells {
        let t = roof_top.entry(Point2D::new(p.x, p.z)).or_insert(p.y);
        *t = (*t).max(p.y);
    }
    let mut decayed: Vec<(Point3D, Block)> = Vec::new();
    for p in rim {
        let chance = if roof.contains(&p) { RIM_DECAY_ROOF } else { RIM_DECAY_WALL };
        if removed.contains(&p) || rng.rand_i32(100) >= chance {
            continue;
        }
        let Some(block) = editor.placed_block(p) else { continue };
        match super::decay_shape(&block, &lookup, uphill(&roof_top, p), rng) {
            None => {
                removed.insert(p);
            }
            Some(b) if b != block => decayed.push((p, b)),
            Some(_) => {}
        }
    }
    stats.decayed = decayed.len() as u32;
    removed.extend(extra.into_iter().filter(|p| alive.contains(p) && p.y >= floor0));
    // Structure removed so far (the rubble's source).
    let mut structure: Vec<Point3D> = removed.iter().copied().collect();
    structure.sort_by_key(|p| (p.x, p.y, p.z));

    // 4. Contents: furniture pieces by their room cells and floor.
    let furniture: HashSet<Point3D> = parts.furniture_cells.iter().copied().filter(|p| alive.contains(p) && !removed.contains(p)).collect();
    let mut item_of: HashMap<(i32, i32, u32), usize> = HashMap::default();
    let mut item_count = 0;
    for room in &parts.room_plan.rooms {
        for item in &room.furniture {
            for &(x, z) in &item.cells {
                item_of.insert((x, z, room.floor), item_count);
            }
            item_count += 1;
        }
    }
    let floor_of = |y: i32| (0..=frame.max_floors()).rev().find(|&f| y >= frame.floor_y(f) - 1);
    let mut pieces: HashMap<usize, Vec<Point3D>> = HashMap::default();
    let mut loose: Vec<Point3D> = Vec::new();
    let mut fur_sorted: Vec<Point3D> = furniture.iter().copied().collect();
    fur_sorted.sort_by_key(|p| (p.x, p.y, p.z));
    for &p in &fur_sorted {
        match floor_of(p.y).and_then(|f| item_of.get(&(p.x, p.z, f))) {
            Some(&i) => pieces.entry(i).or_default().push(p),
            None => loose.push(p),
        }
    }
    let mut groups: Vec<Vec<Point3D>> = {
        let mut keys: Vec<usize> = pieces.keys().copied().collect();
        keys.sort();
        keys.into_iter().map(|k| pieces.remove(&k).unwrap_or_default()).collect()
    };
    groups.extend(loose.into_iter().map(|p| vec![p]));
    for group in groups {
        let goes = group.iter().any(|&p| editor.placed_block(p).is_some_and(|b| always_goes(&b.id))) || rng.rand_i32(100) >= FURNITURE_KEPT;
        if goes {
            removed.extend(group);
            continue;
        }
        stats.furniture_kept += 1;
        if group.len() > 1 && rng.rand_i32(100) < FURNITURE_BROKEN {
            removed.insert(group[rng.rand_i32(group.len() as i32) as usize]);
        }
    }
    // Lights and glass everywhere; most doors (both halves alike).
    for &p in &cells {
        let Some(b) = editor.placed_block(p) else { continue };
        if is_light(&b.id) || is_glass(&b.id) || b.id.is_bed() || (name(&b.id).ends_with("_door") && hash01(seed.wrapping_add(9), p.x, 0, p.z) * 100.0 < DOOR_GONE as f32) {
            removed.insert(p);
        }
    }

    // 5. Rubble: a share of the removed structure falls to the surface below.
    let mut rubble: HashMap<Point3D, Block> = HashMap::default();
    let mut pile: HashMap<Point2D, u32> = HashMap::default();
    for &p in &structure {
        if rng.rand_i32(100) >= RUBBLE_SHARE {
            continue;
        }
        let Some(block) = editor.placed_block(p) else { continue };
        let shaped = name(&block.id).contains("stairs") || name(&block.id).contains("slab");
        if is_glass(&block.id) || is_light(&block.id) || name(&block.id).contains("door") || !(shaped || super::overgrowth::full_block(editor, p)) {
            continue;
        }
        let c = Point2D::new(p.x, p.z);
        let shift = match breach_fall.get(&c) {
            Some(&f) => f * (1 + rng.rand_i32(2)),
            None if rng.rand_i32(10) < 3 => *rng.choose(&[Point2D::new(1, 0), Point2D::new(-1, 0), Point2D::new(0, 1), Point2D::new(0, -1)]),
            None => Point2D::new(0, 0),
        };
        let col = c + shift;
        if !parts.plot_bounds.contains(col) || pile.get(&col).copied().unwrap_or(0) >= PILE_MAX {
            continue;
        }
        // What stands at a cell once the removed blocks are gone, and whether
        // rubble can rest on it.
        let present = |q: Point3D| rubble.contains_key(&q) || (!removed.contains(&q) && !is_air(editor, q));
        let solid = |q: Point3D| {
            rubble.contains_key(&q)
                || (!removed.contains(&q)
                    && (super::overgrowth::full_block(editor, q)
                        || super::block_at(editor, q).is_some_and(|id| name(&id).contains("slab") || name(&id).contains("stairs"))))
        };
        let mut y = p.y;
        let landing = loop {
            if y <= floor0 - 6 {
                break None;
            }
            let q = Point3D::new(col.x, y, col.y);
            if present(q) {
                break None; // something in the way
            }
            if solid(q - Point3D::new(0, 1, 0)) {
                break Some(q);
            }
            y -= 1;
        };
        let Some(q) = landing else { continue };
        let piece = rubble_block(&block, &lookup, rng);
        rubble.insert(q, piece);
        *pile.entry(col).or_insert(0) += 1;
    }

    // Apply: clear, then drop the rubble.
    let air = Block::from_id("minecraft:air".into());
    let mut removed_sorted: Vec<Point3D> = removed.iter().copied().collect();
    removed_sorted.sort_by_key(|p| (p.x, p.y, p.z));
    for &p in &removed_sorted {
        editor.place_block_forced(&air, p).await;
    }
    for (p, b) in &decayed {
        if !removed.contains(p) {
            editor.place_block_forced(b, *p).await;
        }
    }
    let mut rubble_sorted: Vec<(Point3D, Block)> = rubble.into_iter().collect();
    rubble_sorted.sort_by_key(|(p, _)| (p.x, p.y, p.z));
    for (p, b) in &rubble_sorted {
        editor.place_block_forced(b, *p).await;
    }
    stats.rubble = rubble_sorted.len() as u32;
    out.rubble = rubble_sorted.iter().map(|(p, _)| *p).collect();

    // 6. Support: whatever isn't held up goes.
    let mut house: Vec<Point3D> = parts.house_cells.iter().copied().chain(out.rubble.iter().copied()).collect();
    house.sort_by_key(|p| (p.x, p.y, p.z));
    house.dedup();
    let unsupported = unsupported(editor, &house);
    for &p in &unsupported {
        editor.place_block_forced(&air, p).await;
    }
    stats.unsupported = unsupported.len() as u32;
    stats.removed = (removed_sorted.len() + unsupported.len()) as u32;
    out.rubble.retain(|p| !is_air(editor, *p));

    // The columns now open to the sky: their top surviving block.
    let lost: HashSet<Point2D> = removed_sorted.iter().chain(&unsupported).map(|p| Point2D::new(p.x, p.z)).collect();
    let mut lost: Vec<Point2D> = lost.into_iter().collect();
    lost.sort_by_key(|c| (c.x, c.y));
    for c in lost {
        let topmost = (floor0 - 1..=top).rev().map(|y| Point3D::new(c.x, y, c.y)).find(|&p| !is_air(editor, p));
        out.open.extend(topmost);
    }
    (stats, out)
}

/// Rubble for a removed `block`: its own slab or stair (turned any way),
/// cobblestone or gravel, now and then its own full block.
fn rubble_block(block: &Block, materials: &Materials<'_>, rng: &mut RNG) -> Block {
    let mat = materials.of(&block.id);
    let pick = rng.rand_i32(100);
    let own = |form: BlockForm, rng: &mut RNG| mat.and_then(|m| m.get_block(&form, rng).cloned());
    let (id, state) = if pick < 35 {
        (own(BlockForm::Slab, rng), Some(vec![("type", "bottom".to_string())]))
    } else if pick < 55 {
        let facing = rng.choose(&["north", "south", "east", "west"]).to_string();
        (own(BlockForm::Stairs, rng), Some(vec![("facing", facing), ("half", "bottom".to_string())]))
    } else if pick < 65 {
        (own(BlockForm::Block, rng), None)
    } else {
        (None, None)
    };
    match id {
        Some(id) => Block::new(id, state.map(|s| s.into_iter().map(|(k, v)| (k.to_string(), v)).collect()), None),
        None => Block::from_id(if rng.rand_i32(100) < 55 { "minecraft:cobblestone" } else { "minecraft:gravel" }.into()),
    }
}

/// The blocks of `house` (build-area local, air skipped) not held up: not
/// connected to the ground through other blocks, or missing the block they
/// stand on or hang from. Sorted. Reads only; the caller clears them.
pub(super) fn unsupported(editor: &Editor, house: &[Point3D]) -> Vec<Point3D> {
    let mut nodes: HashSet<Point3D> = house.iter().copied().filter(|p| !is_air(editor, *p)).collect();
    let mut gone: HashSet<Point3D> = HashSet::default();
    let down = Point3D::new(0, -1, 0);
    for _ in 0..4 {
        let empty = |q: Point3D| gone.contains(&q) || is_air(editor, q);
        let reached = grounded(&nodes, &empty);
        let mut sorted: Vec<Point3D> = nodes.iter().copied().collect();
        sorted.sort_by_key(|p| (p.x, p.y, p.z));
        let mut this_round: Vec<Point3D> = Vec::new();
        for &p in &sorted {
            let Some(b) = editor.placed_block(p).or_else(|| super::block_at(editor, p).map(Block::from_id)) else { continue };
            let upper_door = name(&b.id).ends_with("_door") && !empty(p + down) && editor.placed_block(p + down).is_some_and(|l| name(&l.id).ends_with("_door"));
            let floating = !reached.contains(&p)
                || (needs_floor(&b.id) && empty(p + down) && !upper_door)
                || hangs_on(&b, p).is_some_and(|q| empty(q));
            if floating {
                this_round.push(p);
            }
        }
        if this_round.is_empty() {
            break;
        }
        for p in this_round {
            nodes.remove(&p);
            gone.insert(p);
        }
    }
    let mut gone: Vec<Point3D> = gone.into_iter().collect();
    gone.sort_by_key(|p| (p.x, p.y, p.z));
    gone
}

/// The `nodes` connected to the ground: flood fill from every node resting
/// on something outside `nodes` that isn't `empty` (the terrain).
pub(super) fn grounded(nodes: &HashSet<Point3D>, empty: &dyn Fn(Point3D) -> bool) -> HashSet<Point3D> {
    let down = Point3D::new(0, -1, 0);
    let mut sorted: Vec<Point3D> = nodes.iter().copied().collect();
    sorted.sort_by_key(|p| (p.x, p.y, p.z));
    let mut stack: Vec<Point3D> = sorted.into_iter().filter(|&p| !nodes.contains(&(p + down)) && !empty(p + down)).collect();
    let mut reached: HashSet<Point3D> = stack.iter().copied().collect();
    while let Some(p) = stack.pop() {
        for d in [Point3D::new(1, 0, 0), Point3D::new(-1, 0, 0), Point3D::new(0, 1, 0), down, Point3D::new(0, 0, 1), Point3D::new(0, 0, -1)] {
            let n = p + d;
            if nodes.contains(&n) && reached.insert(n) {
                stack.push(n);
            }
        }
    }
    reached
}

/// Checks for a ruin (in place of the building invariants): nothing left
/// floating and no rubble outside the plot.
pub fn check_ruin(editor: &Editor, parts: &HouseParts<'_>, cut: &RuinCut) -> Result<(), String> {
    let nodes: HashSet<Point3D> = parts.house_cells.iter().chain(&cut.rubble).copied().filter(|p| !is_air(editor, *p)).collect();
    let reached = grounded(&nodes, &|q| is_air(editor, q));
    let mut floating: Vec<Point3D> = nodes.iter().copied().filter(|p| !reached.contains(p)).collect();
    floating.sort_by_key(|p| (p.x, p.y, p.z));
    if let Some(p) = floating.first() {
        return Err(format!("ruin: {} blocks float (not connected to the ground), first at {p:?}", floating.len()));
    }
    if let Some(p) = cut.rubble.iter().find(|p| !parts.plot_bounds.contains(Point2D::new(p.x, p.z))) {
        return Err(format!("ruin: rubble at {p:?} lies outside the plot"));
    }
    Ok(())
}

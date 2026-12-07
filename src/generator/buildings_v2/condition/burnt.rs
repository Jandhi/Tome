//! Burnt houses: a finished house after a fire. Where a ruin crumbles evenly,
//! a fire starts somewhere and spreads, so one end may be gutted while the far
//! end is only smoke-stained. One severity per house (`0.45..=1`) sets how far
//! it got.
//!
//! 1. **Heat.** The fire starts at a random spot on the ground floor. Heat
//!    falls off across the house from there, rises up it (fire climbs), and has
//!    patchy noise ([`Fire::heat`]). Every later step reads it.
//! 2. **Fire.** A block burns when its `burn` rate (`data/conditions.yaml`)
//!    times its heat passes a threshold: planks and plaster first, the timber
//!    frame much later, so a charred skeleton outlasts its walls. The roof falls
//!    with its timbers, whatever its tiles. Masonry never burns, but where the
//!    fire was hottest the tops of the walls come down with the roof.
//!    The ground floor's slab and everything below it stay.
//! 3. **Contents.** Furniture burns except stone and iron pieces; lights, beds,
//!    hangings and wooden doors go everywhere, glass wherever the fire came near.
//! 4. **Rubble and support** as for a ruin: a share of the masonry and tiles
//!    that fell lands on the surface below; anything left unsupported goes.
//! 5. **Char and soot.** What remains walks its material's `charred` chain by
//!    its heat: logs darken, then go ashy grey, planks go dark, and charcoal
//!    shows where timber burnt through; plaster and stone go from smoke-stained
//!    to black, with plumes up from every opening.
//! 6. **Debris.** Fallen charred beams and drifts of ash on the floors, and the
//!    odd dead campfire, one sometimes still smoking. Nothing grows.

use noise::{NoiseFn, Perlin};

use crate::editor::Editor;
use crate::geometry::{Point2D, Point3D};
use crate::minecraft::{Block, BlockForm, BlockID};
use crate::noise::RNG;
use crate::util::{HashMap, HashSet};

use super::ruin::{is_glass, is_light, name, rand01, unsupported, RuinCut};
use super::{is_air, DamageStats, HouseParts, Materials};
use crate::generator::buildings_v2::pipeline::BuildCtx;
use crate::generator::buildings_v2::walls::segment_cells;
use crate::generator::materials::Material;

/// Severity is rolled in `SEVERITY_MIN..=1`.
const SEVERITY_MIN: f32 = 0.45;
/// A block burns when `burn rate x heat` passes this.
const BURN_AT: f32 = 0.45;
/// Heat where the fire started and at the far end of the house, per severity.
const HEAT_NEAR: f32 = 1.0;
const HEAT_FAR: f32 = 0.45;
/// Heat added towards the top of the house, per severity.
const HEAT_RISE: f32 = 0.3;
/// The lowest rows of a wall burn least: heat taken off the first two.
const HEAT_LOW: [f32; 2] = [0.3, 0.12];
/// Heat noise amplitude and frequency: ragged edges, not an even front.
const HEAT_NOISE: f32 = 0.35;
const HEAT_FREQ: f64 = 1.0 / 4.5;
/// The same for the roof and for soot, which follow the fire more evenly.
const SMOOTH_NOISE: f32 = 0.16;
const SMOOTH_FREQ: f64 = 1.0 / 9.0;
/// Heat above which furniture burns and glass breaks.
const CONTENTS_AT: f32 = 0.25;
/// Masonry comes down where the heat over a wall column passes this: the share
/// of the wall's height lost per heat above it.
const COLLAPSE_AT: f32 = 0.62;
const COLLAPSE: f32 = 1.0;
/// Share (in 100) of the fallen masonry and tiles that lands as rubble; timber
/// goes to ash.
const RUBBLE_SHARE: i32 = 14;
/// Tallest rubble pile.
const PILE_MAX: u32 = 2;
/// Heat for each step along a `charred` chain: on timber, on plaster (pale, so
/// smoke shows early) and on masonry.
const CHAR_LEVELS: [f32; 3] = [0.15, 0.42, 0.66];
const PLASTER_LEVELS: [f32; 3] = [0.2, 0.42, f32::MAX];
const SOOT_LEVELS: [f32; 3] = [0.55, 0.85, f32::MAX];
/// Charcoal shows only where timber burnt through: chance (in 100) for a wood
/// block beside one that burnt away.
const CHARCOAL: i32 = 35;
/// Heat added for soot over an opening (rows above it, a column either side),
/// where flames licked out.
const PLUME: f32 = 0.18;
const PLUME_ROWS: i32 = 3;
/// Per-block jitter on the charring steps, so they blend rather than band.
const CHAR_DITHER: f32 = 0.2;
const SOOT_DITHER: f32 = 0.1;
/// The smallest piece of roof that stays up on its own.
const ROOF_PIECE_MIN: usize = 30;
/// Ash drifts over the floors where noise (`0..1`) plus a share of the heat
/// passes the first, deep (dark) past the second.
const ASH_AT: [f32; 2] = [0.75, 0.95];

/// Pieces that come through a fire.
fn fireproof(id: &BlockID) -> bool {
    let n = name(id);
    ["cauldron", "anvil", "furnace", "smoker", "stonecutter", "grindstone", "iron_door", "iron_bars", "chain"]
        .iter()
        .any(|k| n.contains(k))
}

/// How readily `id` burns (`0..=1`): its material group's rate; for blocks
/// of no material, cloth and straw burn fully, the rest by `burn_default`.
/// Fired clay never does, whatever its group.
fn burn_rate(id: &BlockID, ctx_rates: &super::ConditionData, materials: &Materials<'_>) -> f32 {
    if name(id).contains("terracotta") {
        return 0.0;
    }
    if let Some(m) = materials.of(id) {
        if let Some(&r) = ctx_rates.burn.get(m.group()) {
            return r;
        }
    }
    let n = name(id);
    if ["wool", "carpet", "hay", "banner", "leaves", "bookshelf", "planks", "log", "wood"].iter().any(|k| n.contains(k)) {
        return 1.0;
    }
    if fireproof(id) || ["stone", "brick", "deepslate", "blackstone", "cobble", "andesite", "tuff", "sandstone", "terracotta", "concrete"].iter().any(|k| n.contains(k)) {
        return 0.0;
    }
    ctx_rates.burn_default
}

/// How the fire spread through one house.
struct Fire {
    severity: f32,
    /// Where it started.
    origin: Point2D,
    /// Distance from there to the farthest corner.
    reach: f32,
    floor0: i32,
    /// Height from the ground floor to the top of the house.
    span: f32,
    noise: Perlin,
}

impl Fire {
    /// Smooth noise in `0..=1`.
    fn n01(&self, x: f64, y: f64, z: f64) -> f32 {
        (self.noise.get([x, y, z]) as f32 * 0.8 + 0.5).clamp(0.0, 1.0)
    }

    /// Heat at `p`, about `0..=1.3`, with ragged edges (what burns through).
    fn heat(&self, p: Point3D) -> f32 {
        self.spread(p) + self.patch(p, HEAT_FREQ, HEAT_NOISE)
    }

    /// Heat at `p` with broad, soft variation (the roof, soot).
    fn smooth_heat(&self, p: Point3D) -> f32 {
        self.spread(p) + self.patch(p, SMOOTH_FREQ, SMOOTH_NOISE)
    }

    fn patch(&self, p: Point3D, f: f64, amplitude: f32) -> f32 {
        amplitude * (self.n01(p.x as f64 * f, p.y as f64 * f, p.z as f64 * f) - 0.5)
    }

    /// How far the fire got: severity, less with distance, more up the house.
    fn spread(&self, p: Point3D) -> f32 {
        let (dx, dz) = ((p.x - self.origin.x) as f32, (p.z - self.origin.y) as f32);
        let away = ((dx * dx + dz * dz).sqrt() / self.reach).min(1.0);
        let up = ((p.y - self.floor0) as f32 / self.span).clamp(0.0, 1.0);
        self.severity * (HEAT_NEAR + (HEAT_FAR - HEAT_NEAR) * away + HEAT_RISE * up)
    }
}

/// Burn a finished house. Draws from `ctx.rng` (the house's `condition`
/// stream).
pub async fn burn(ctx: &mut BuildCtx<'_>, parts: &HouseParts<'_>) -> (DamageStats, RuinCut) {
    let mut stats = DamageStats::default();
    let editor: &Editor = &*ctx.editor;
    let rates = &ctx.data.conditions;
    let lookup = Materials::new(&ctx.data.materials);
    let rng: &mut RNG = &mut *ctx.rng;
    let severity = SEVERITY_MIN + (1.0 - SEVERITY_MIN) * rand01(rng);
    stats.severity = severity;
    let seed = rng.next_i64() as u32;
    let noise = Perlin::new(seed);

    let floor0 = parts.frame.floor_y(0);
    let fb = parts.footprint.bounds();
    let extent = crate::geometry::Rect2D::from_points(fb.min() - Point2D::new(2, 2), fb.max() + Point2D::new(2, 2));
    let mut out = RuinCut { severity, ..Default::default() };

    let mut cells: Vec<Point3D> = parts
        .house_cells
        .iter()
        .copied()
        .filter(|p| p.y >= floor0 && extent.contains(Point2D::new(p.x, p.z)) && !is_air(editor, *p))
        .collect();
    cells.sort_by_key(|p| (p.x, p.y, p.z));
    cells.dedup();
    let Some(top) = cells.iter().map(|p| p.y).max() else { return (stats, out) };
    let span = (top - floor0).max(1) as f32;
    let roof: HashSet<Point3D> = parts.roof_cells.iter().copied().collect();
    let furniture: HashSet<Point3D> = parts.furniture_cells.iter().copied().collect();
    let frame: HashSet<Point3D> = parts.frame_cells.iter().copied().collect();
    let wall_columns = parts.wall_columns();
    let mut inside: Vec<Point2D> = parts.footprint.filled_points().into_iter().filter(|c| !wall_columns.contains(c)).collect();
    inside.sort_by_key(|c| (c.x, c.y));
    let origin = if inside.is_empty() { fb.midpoint() } else { *rng.choose(&inside) };
    let reach = [fb.min(), fb.max(), Point2D::new(fb.min().x, fb.max().y), Point2D::new(fb.max().x, fb.min().y)]
        .iter()
        .map(|c| (((c.x - origin.x).pow(2) + (c.y - origin.y).pow(2)) as f32).sqrt())
        .fold(1.0, f32::max);
    let fire = Fire { severity, origin, reach, floor0, span, noise };

    // How high the masonry still stands in each wall column.
    let mut wall_top: HashMap<Point2D, i32> = HashMap::default();
    for p in cells.iter().filter(|p| !furniture.contains(p) && !roof.contains(p)) {
        let t = wall_top.entry(Point2D::new(p.x, p.z)).or_insert(p.y);
        *t = (*t).max(p.y);
    }
    let stands_to = |c: Point2D| -> i32 {
        let Some(&t) = wall_top.get(&c).filter(|_| wall_columns.contains(&c)) else { return i32::MAX };
        let lost = (fire.heat(Point3D::new(c.x, t, c.y)) - COLLAPSE_AT).max(0.0) * COLLAPSE;
        t - ((t - floor0 + 1) as f32 * lost.min(0.7)).round() as i32
    };

    // 2-3. Fire and contents.
    let mut removed: HashSet<Point3D> = HashSet::default();
    for &p in &cells {
        let Some(block) = editor.placed_block(p) else { continue };
        let id = &block.id;
        let heat = fire.heat(p);
        let gone = if is_light(id) || id.is_bed() || name(id).contains("banner") || (name(id).ends_with("_door") && !name(id).contains("iron")) {
            true
        } else if is_glass(id) {
            heat > CONTENTS_AT
        } else if roof.contains(&p) {
            fire.smooth_heat(p) > BURN_AT || p.y > stands_to(Point2D::new(p.x, p.z))
        } else if furniture.contains(&p) {
            !fireproof(id) && heat > CONTENTS_AT
        } else {
            let rate = burn_rate(id, rates, &lookup);
            let rate = if frame.contains(&p) { rate.min(rates.burn_frame) } else { rate };
            let low = HEAT_LOW.get((p.y - floor0) as usize).filter(|_| wall_columns.contains(&Point2D::new(p.x, p.z))).copied().unwrap_or(0.0);
            rate * (heat - low) > BURN_AT || (rate == 0.0 && p.y > stands_to(Point2D::new(p.x, p.z)))
        };
        if gone {
            removed.insert(p);
        }
    }

    // Scraps of roof cut off by the fire come down too.
    let standing: HashSet<Point3D> = roof.iter().copied().filter(|p| !removed.contains(p) && !is_air(editor, *p)).collect();
    removed.extend(small_pieces(&standing, ROOF_PIECE_MIN));

    // 4. Rubble: charred pieces of what fell, on the surface below.
    let mut rubble: HashMap<Point3D, Block> = HashMap::default();
    let mut pile: HashMap<Point2D, u32> = HashMap::default();
    let mut fell: Vec<Point3D> = removed.iter().copied().filter(|p| !furniture.contains(p)).collect();
    fell.sort_by_key(|p| (p.x, p.y, p.z));
    for &p in &fell {
        if rng.rand_i32(100) >= RUBBLE_SHARE {
            continue;
        }
        let Some(block) = editor.placed_block(p) else { continue };
        let unburnt = burn_rate(&block.id, rates, &lookup) < 0.5;
        if !unburnt || is_glass(&block.id) || is_light(&block.id) || name(&block.id).contains("door") || !super::overgrowth::full_block(editor, p) {
            continue;
        }
        let col = Point2D::new(p.x, p.z);
        if !parts.plot_bounds.contains(col) || pile.get(&col).copied().unwrap_or(0) >= PILE_MAX {
            continue;
        }
        let present = |q: Point3D| rubble.contains_key(&q) || (!removed.contains(&q) && !is_air(editor, q));
        let solid = |q: Point3D| rubble.contains_key(&q) || (!removed.contains(&q) && super::overgrowth::full_block(editor, q));
        let mut y = p.y;
        let landing = loop {
            if y <= floor0 - 6 {
                break None;
            }
            let q = Point3D::new(col.x, y, col.y);
            if present(q) {
                break None;
            }
            if solid(q - Point3D::new(0, 1, 0)) {
                break Some(q);
            }
            y -= 1;
        };
        // Not perched on a wall that still stands.
        let Some(q) = landing.filter(|q| q.y <= floor0 || !wall_columns.contains(&col)) else { continue };
        rubble.insert(q, charred_rubble(&block, &lookup, rng));
        *pile.entry(col).or_insert(0) += 1;
    }

    let air = Block::from_id("minecraft:air".into());
    let mut removed_sorted: Vec<Point3D> = removed.iter().copied().collect();
    removed_sorted.sort_by_key(|p| (p.x, p.y, p.z));
    let burnt_wood: HashSet<Point3D> = removed_sorted
        .iter()
        .copied()
        .filter(|p| frame.contains(p) && !roof.contains(p))
        .collect();
    for &p in &removed_sorted {
        editor.place_block_forced(&air, p).await;
    }
    let mut rubble_sorted: Vec<(Point3D, Block)> = rubble.into_iter().collect();
    rubble_sorted.sort_by_key(|(p, _)| (p.x, p.y, p.z));
    for (p, b) in &rubble_sorted {
        editor.place_block_forced(b, *p).await;
    }
    out.rubble = rubble_sorted.iter().map(|(p, _)| *p).collect();
    stats.rubble = out.rubble.len() as u32;

    let mut house: Vec<Point3D> = parts.house_cells.iter().copied().chain(out.rubble.iter().copied()).collect();
    house.sort_by_key(|p| (p.x, p.y, p.z));
    house.dedup();
    let loose = unsupported(editor, &house);
    for &p in &loose {
        editor.place_block_forced(&air, p).await;
    }
    stats.unsupported = loose.len() as u32;
    stats.removed = (removed_sorted.len() + loose.len()) as u32;
    out.rubble.retain(|p| !is_air(editor, *p));

    // 5. Char and soot on everything left from the ground floor's slab up.
    let over_opening = plume_cells(parts);
    let beside_burnt = |p: Point3D| {
        [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, 0, 1), (0, 0, -1)].iter().any(|&(x, y, z)| burnt_wood.contains(&(p + Point3D::new(x, y, z))))
    };
    let left: Vec<Point3D> = house.iter().copied().filter(|p| p.y >= floor0 - 1 && extent.contains(Point2D::new(p.x, p.z)) && !is_air(editor, *p)).collect();
    // How far along its chain each block goes, masonry and plaster apart from
    // timber so their soot can be tidied into whole patches.
    let mut soot: HashMap<Point3D, usize> = HashMap::default();
    let mut char: Vec<(Point3D, usize)> = Vec::new();
    for &p in &left {
        let Some(mat) = editor.placed_block(p).and_then(|b| lookup.of(&b.id)) else { continue };
        let jitter = rand01(rng) - 0.5;
        if mat.group() == "wood" {
            let heat = fire.heat(p) + CHAR_DITHER * jitter;
            char.push((p, CHAR_LEVELS.iter().filter(|&&t| heat >= t).count()));
            continue;
        }
        let levels = if mat.group() == "misc" { PLASTER_LEVELS } else { SOOT_LEVELS };
        let heat = fire.smooth_heat(p) + SOOT_DITHER * jitter + if over_opening.contains(&p) { PLUME } else { 0.0 };
        soot.insert(p, levels.iter().filter(|&&t| heat >= t).count());
    }
    let mut steps = without_lone_cells(&soot);
    steps.extend(char);
    for p in left {
        let Some(&level) = steps.get(&p) else { continue };
        let Some(block) = editor.placed_block(p) else { continue };
        let Some(mat) = lookup.of(&block.id) else { continue };
        let Some(form) = mat.get_form(&block.id) else { continue };
        if frame.contains(&p) && mat.group() == "wood" && form == BlockForm::Block && beside_burnt(p) && rng.rand_i32(100) < CHARCOAL {
            editor.place_block_forced(&Block::from_id("minecraft:coal_block".into()), p).await;
            stats.charred += 1;
            continue;
        }
        let ramp = Material::charred_ramp(mat.id(), lookup.all);
        // The deepest step at or below the level that has this shape.
        let target = level.min(ramp.len() - 1);
        let Some(step) = (1..=target).rev().map(|i| &ramp[i]).find(|m| lookup.all[*m].has_form(&form)) else { continue };
        let Some(id) = lookup.all[step].get_block(&form, rng).cloned() else { continue };
        if id != block.id {
            editor.place_block_forced(&Block { id, state: block.state.clone(), data: block.data.clone() }, p).await;
            stats.charred += 1;
        }
    }

    // 6. Debris on the floors now open to the sky.
    let lost: HashSet<Point2D> = removed_sorted.iter().chain(&loose).map(|p| Point2D::new(p.x, p.z)).collect();
    let mut lost: Vec<Point2D> = lost.into_iter().collect();
    lost.sort_by_key(|c| (c.x, c.y));
    for c in lost {
        let topmost = (floor0 - 1..=top).rev().map(|y| Point3D::new(c.x, y, c.y)).find(|&p| !is_air(editor, p));
        out.open.extend(topmost);
    }
    // Indoor floor cells (never a wall top) with room on them.
    let indoors: HashSet<Point2D> = inside.into_iter().collect();
    let mut floors: Vec<Point3D> = out
        .open
        .iter()
        .filter(|p| !furniture.contains(*p))
        .map(|&p| p + Point3D::new(0, 1, 0))
        .filter(|&p| indoors.contains(&Point2D::new(p.x, p.z)) && super::overgrowth::full_block(editor, p - Point3D::new(0, 1, 0)))
        .collect();
    rng.shuffle(&mut floors);
    let mut free: HashSet<Point3D> = floors.iter().copied().collect();

    // Roof beams, where they fell.
    let mut beams = 1 + floors.len() / 22;
    for &p in &floors {
        if beams == 0 {
            break;
        }
        let (axis, step) = *rng.choose(&[("x", Point3D::new(1, 0, 0)), ("z", Point3D::new(0, 0, 1))]);
        let length = 3 + rng.rand_i32(3);
        let cells: Vec<Point3D> = (0..length).map(|i| p + Point3D::new(step.x * i, 0, step.z * i)).collect();
        if !cells.iter().all(|c| free.contains(c)) {
            continue;
        }
        for (i, c) in cells.iter().copied().enumerate() {
            // Burnt through at one end, the rest dark or ashy like the frame.
            let heat = fire.heat(c) + CHAR_DITHER * (rand01(rng) - 0.5);
            let wood = Material::charred_ramp(&"dark_oak_log".into(), lookup.all);
            let step = &wood[CHAR_LEVELS[1..].iter().filter(|&&t| heat >= t).count().min(wood.len() - 1)];
            let beam = if i == 0 {
                Block::from_id("minecraft:coal_block".into())
            } else {
                let id = lookup.all.get(step).and_then(|m| m.get_block(&BlockForm::Block, rng)).cloned().unwrap_or_else(|| "minecraft:dark_oak_log".into());
                Block::new(id, Some([("axis".to_string(), axis.to_string())].into_iter().collect()), None)
            };
            editor.place_block_forced(&beam, c).await;
            free.remove(&c);
        }
        beams -= 1;
    }

    let mut campfires = 1 + rng.rand_i32(2);
    let mut smoking = severity > 0.6;
    for p in floors {
        if !free.contains(&p) {
            continue;
        }
        let heat = fire.heat(p);
        if campfires > 0 && heat > CHAR_LEVELS[1] {
            let id = if smoking { "minecraft:campfire[lit=true]" } else { "minecraft:campfire[lit=false]" };
            editor.place_block_forced(&crate::minecraft::string_to_block(id).expect("campfire"), p).await;
            smoking = false;
            campfires -= 1;
            continue;
        }
        let drift = fire.n01(p.x as f64 * 0.3, 40.5, p.z as f64 * 0.3) + 0.4 * heat;
        if drift > ASH_AT[0] {
            let ash = if drift > ASH_AT[1] { "minecraft:gray_carpet" } else { "minecraft:light_gray_carpet" };
            editor.place_block_forced(&Block::from_id(ash.into()), p).await;
            stats.ash += 1;
        }
    }
    (stats, out)
}

/// `levels` with every cell that matches none of its face neighbours moved to
/// the level most of them have, so soot forms patches rather than specks.
fn without_lone_cells(levels: &HashMap<Point3D, usize>) -> HashMap<Point3D, usize> {
    let sides = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)];
    let mut out = levels.clone();
    for (&p, &level) in levels {
        let around: Vec<usize> = sides.iter().filter_map(|&(x, y, z)| levels.get(&(p + Point3D::new(x, y, z))).copied()).collect();
        let alike = around.iter().filter(|&&l| l == level).count();
        if alike <= 1 && around.len() > 2 {
            let most = around.iter().copied().max_by_key(|&l| (around.iter().filter(|&&o| o == l).count(), l));
            out.insert(p, most.unwrap_or(level));
        }
    }
    out
}

/// The cells of `cells` in connected pieces (edges and corners count) smaller
/// than `min`.
fn small_pieces(cells: &HashSet<Point3D>, min: usize) -> Vec<Point3D> {
    let mut seen: HashSet<Point3D> = HashSet::default();
    let mut out = Vec::new();
    for &start in cells {
        if !seen.insert(start) {
            continue;
        }
        let mut piece = vec![start];
        let mut i = 0;
        while i < piece.len() {
            let p = piece[i];
            i += 1;
            for d in 0..27 {
                let q = p + Point3D::new(d % 3 - 1, d / 3 % 3 - 1, d / 9 - 1);
                if cells.contains(&q) && seen.insert(q) {
                    piece.push(q);
                }
            }
        }
        if piece.len() < min {
            out.extend(piece);
        }
    }
    out
}

/// The wall cells soot streaks up from every opening: the rows above it
/// (`PLUME_ROWS`), a column either side.
fn plume_cells(parts: &HouseParts<'_>) -> HashSet<Point3D> {
    let mut out: HashSet<Point3D> = HashSet::default();
    for seg in &parts.walls.segments {
        let cells = segment_cells(seg);
        for o in &seg.openings {
            let top = seg.base_y + (o.y_offset + o.height) as i32;
            for i in (o.offset as i64 - 1)..=(o.offset + o.width) as i64 {
                let Some(c) = (i >= 0).then(|| cells.get(i as usize)).flatten() else { continue };
                for dy in 0..PLUME_ROWS {
                    out.insert(Point3D::new(c.x, top + dy, c.y));
                }
            }
        }
    }
    out
}

/// A charred piece of a fallen block: its material's last charred step as a
/// slab or stair, else blackstone, gravel or cobbled deepslate.
fn charred_rubble(block: &Block, materials: &Materials<'_>, rng: &mut RNG) -> Block {
    let last = materials.of(&block.id).map(|m| Material::charred_ramp(m.id(), materials.all)).and_then(|r| r.last().cloned());
    let pick = rng.rand_i32(100);
    let shaped = |form: BlockForm, rng: &mut RNG| last.as_ref().and_then(|m| materials.all[m].get_block(&form, rng).cloned());
    let state = |pairs: &[(&str, String)]| Some(pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect());
    let (id, st) = if pick < 50 {
        (shaped(BlockForm::Slab, rng), state(&[("type", "bottom".into())]))
    } else if pick < 85 {
        let facing = rng.choose(&["north", "south", "east", "west"]).to_string();
        (shaped(BlockForm::Stairs, rng), state(&[("facing", facing), ("half", "bottom".into())]))
    } else {
        (None, None)
    };
    match id {
        Some(id) => Block::new(id, st, None),
        None => {
            let pick = *rng.choose(&["minecraft:blackstone", "minecraft:gravel", "minecraft:cobbled_deepslate"]);
            Block::from_id(pick.into())
        }
    }
}

#[cfg(test)]
mod tests;

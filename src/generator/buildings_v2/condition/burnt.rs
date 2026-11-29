//! Burnt houses: a finished house after a fire. Where a ruin crumbles
//! evenly, fire takes what burns: timber, planks, wool and plaster go, and
//! stone stands as a blackened shell. One severity per house (`0.45..=1`)
//! sets how far the fire got.
//!
//! 1. **Fire.** Each block burns by its material group's `burn` rate
//!    (`data/conditions.yaml`: wood and flowers 1, plaster and wool 0.9, stone
//!    0) times the heat at the block: severity, more up the house (fire
//!    climbs), and noise. The roof falls whatever its tiles: its timbers burn.
//!    Upper floors burn through; the ground floor's slab and everything below
//!    it stay.
//! 2. **Contents.** Furniture burns except stone and iron pieces (furnaces,
//!    cauldrons, anvils, grindstones); lights, glass, beds and wooden doors go.
//! 3. **Rubble and support** as for a ruin: a share of what fell lands on the
//!    surface below as charred pieces; anything left unsupported goes.
//! 4. **Char and soot.** What remains walks its material's `charred` chain:
//!    surviving timber mostly to the last step (charcoal-dark), stone by a
//!    soot score that rises up the walls and streaks up from every opening,
//!    where flames licked out.
//! 5. **Ash.** Grey ash on the open floors and the odd dead campfire, one
//!    sometimes still smoking. Nothing grows: no moss, grass or vines.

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
const BURN_AT: f32 = 0.3;
/// Heat: severity times this floor plus the share up the house, plus noise.
const HEAT_BASE: f32 = 0.55;
const HEAT_RISE: f32 = 0.45;
const HEAT_NOISE: f32 = 0.3;
const HEAT_FREQ: f64 = 1.0 / 3.5;
/// The roof falls where this noise (`0..1`) is under `ROOF_FALL + severity x
/// ROOF_FALL_SEVERITY`, by column.
const ROOF_FALL: f32 = 0.7;
const ROOF_FALL_SEVERITY: f32 = 0.3;
/// Share (in 100) of what fell that lands as rubble; only what doesn't burn
/// (roof tiles, stone) falls as blocks, timber goes to ash.
const RUBBLE_SHARE: i32 = 10;
/// Tallest rubble pile.
const PILE_MAX: u32 = 1;
/// Soot thresholds for the first and second charred step on stone.
const SOOT_LEVELS: [f32; 2] = [0.5, 0.75];
/// Soot: a base, plus severity and height up the house.
const SOOT_BASE: f32 = 0.1;
const SOOT_SEVERITY: f32 = 0.25;
const SOOT_RISE: f32 = 0.35;
/// Soot noise amplitude: patches rather than an even coat.
const SOOT_NOISE: f32 = 0.5;
/// Soot added over an opening (rows above it, a column either side).
const PLUME: f32 = 0.45;
const PLUME_ROWS: i32 = 3;
/// Share (in 100) of open floor under ash.
const ASH: i32 = 35;

/// Pieces that come through a fire.
fn fireproof(id: &BlockID) -> bool {
    let n = name(id);
    ["cauldron", "anvil", "furnace", "smoker", "stonecutter", "grindstone", "iron_door", "iron_bars", "chain"]
        .iter()
        .any(|k| n.contains(k))
}

/// How readily `id` burns (`0..=1`): its material group's rate; for blocks
/// of no material, cloth and straw burn fully, the rest by `burn_default`.
fn burn_rate(id: &BlockID, ctx_rates: &super::ConditionData, materials: &Materials<'_>) -> f32 {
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
    let n01 = |x: f64, y: f64, z: f64| (noise.get([x, y, z]) as f32 * 0.8 + 0.5).clamp(0.0, 1.0);

    // 1-2. Fire and contents.
    let mut removed: HashSet<Point3D> = HashSet::default();
    for &p in &cells {
        let Some(block) = editor.placed_block(p) else { continue };
        let id = &block.id;
        let gone = if roof.contains(&p) {
            n01(p.x as f64 * 0.21, 3.7, p.z as f64 * 0.21) < ROOF_FALL + ROOF_FALL_SEVERITY * severity
        } else if furniture.contains(&p) {
            !fireproof(id)
        } else if is_light(id) || is_glass(id) || id.is_bed() || (name(id).ends_with("_door") && !name(id).contains("iron")) {
            true
        } else {
            let frac = (p.y - floor0) as f32 / span;
            let f = HEAT_FREQ;
            let heat = severity * (HEAT_BASE + HEAT_RISE * frac) + HEAT_NOISE * (n01(p.x as f64 * f, p.y as f64 * f, p.z as f64 * f) - 0.5);
            burn_rate(id, rates, &lookup) * heat > BURN_AT
        };
        if gone {
            removed.insert(p);
        }
    }

    // 3. Rubble: charred pieces of what fell, on the surface below.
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
        let Some(q) = landing else { continue };
        rubble.insert(q, charred_rubble(&block, &lookup, rng));
        *pile.entry(col).or_insert(0) += 1;
    }

    let air = Block::from_id("minecraft:air".into());
    let mut removed_sorted: Vec<Point3D> = removed.iter().copied().collect();
    removed_sorted.sort_by_key(|p| (p.x, p.y, p.z));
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

    // 4. Char and soot on everything left from the ground floor's slab up.
    let plume = plume_cells(parts);
    let mut left: Vec<Point3D> = house.iter().copied().filter(|p| p.y >= floor0 - 1 && extent.contains(Point2D::new(p.x, p.z)) && !is_air(editor, *p)).collect();
    left.dedup();
    for p in left {
        let Some(block) = editor.placed_block(p) else { continue };
        let Some(mat) = lookup.of(&block.id) else { continue };
        let Some(form) = mat.get_form(&block.id) else { continue };
        let ramp = Material::charred_ramp(mat.id(), lookup.all);
        if ramp.len() < 2 {
            continue;
        }
        let level = if burn_rate(&block.id, rates, &lookup) >= 0.5 {
            // Timber that survived is charred through, mostly to the last step.
            if rng.rand_i32(100) < (60.0 + 40.0 * severity) as i32 { 2 } else { 1 }
        } else {
            let frac = ((p.y - floor0) as f32 / span).clamp(0.0, 1.0);
            let soot = SOOT_BASE + SOOT_SEVERITY * severity + SOOT_RISE * frac
                + if plume.contains(&p) { PLUME } else { 0.0 }
                + SOOT_NOISE * (n01(p.x as f64 * 0.3, p.y as f64 * 0.3 + 9.0, p.z as f64 * 0.3) - 0.5);
            SOOT_LEVELS.iter().filter(|&&t| soot >= t).count()
        };
        if level == 0 {
            continue;
        }
        // The deepest step at or below the level that has this shape.
        let target = level.min(ramp.len() - 1);
        let Some(step) = (1..=target).rev().map(|i| &ramp[i]).find(|m| lookup.all[*m].has_form(&form)) else { continue };
        let Some(id) = lookup.all[step].get_block(&form, rng).cloned() else { continue };
        if id != block.id {
            editor.place_block_forced(&Block { id, state: block.state.clone(), data: block.data.clone() }, p).await;
            stats.charred += 1;
        }
    }

    // 5. Ash on the floors now open to the sky, and the odd dead campfire.
    let lost: HashSet<Point2D> = removed_sorted.iter().chain(&loose).map(|p| Point2D::new(p.x, p.z)).collect();
    let mut lost: Vec<Point2D> = lost.into_iter().collect();
    lost.sort_by_key(|c| (c.x, c.y));
    for c in lost {
        let topmost = (floor0 - 1..=top).rev().map(|y| Point3D::new(c.x, y, c.y)).find(|&p| !is_air(editor, p));
        out.open.extend(topmost);
    }
    let mut floors: Vec<Point3D> = out
        .open
        .iter()
        .copied()
        .filter(|&p| super::overgrowth::full_block(editor, p) && is_air(editor, p + Point3D::new(0, 1, 0)) && parts.footprint.contains(Point2D::new(p.x, p.z)))
        .collect();
    let mut campfires = 1 + rng.rand_i32(2);
    rng.shuffle(&mut floors);
    for p in floors {
        let above = p + Point3D::new(0, 1, 0);
        if campfires > 0 {
            // The first one sometimes still smokes.
            let lit = campfires == 2 || rng.rand_i32(2) == 0;
            let id = if lit && severity > 0.6 { "minecraft:campfire[lit=true]" } else { "minecraft:campfire[lit=false]" };
            editor.place_block_forced(&crate::minecraft::string_to_block(id).expect("campfire"), above).await;
            campfires -= 1;
            continue;
        }
        if rng.rand_i32(100) < ASH {
            let ash = if rng.rand_i32(3) == 0 { "minecraft:gray_carpet" } else { "minecraft:light_gray_carpet" };
            editor.place_block_forced(&Block::from_id(ash.into()), above).await;
            stats.ash += 1;
        }
    }
    (stats, out)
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
/// slab or stair, else coal, blackstone or gravel.
fn charred_rubble(block: &Block, materials: &Materials<'_>, rng: &mut RNG) -> Block {
    let last = materials.of(&block.id).map(|m| Material::charred_ramp(m.id(), materials.all)).and_then(|r| r.last().cloned());
    let pick = rng.rand_i32(100);
    let shaped = |form: BlockForm, rng: &mut RNG| last.as_ref().and_then(|m| materials.all[m].get_block(&form, rng).cloned());
    let state = |pairs: &[(&str, String)]| Some(pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect());
    let (id, st) = if pick < 35 {
        (shaped(BlockForm::Slab, rng), state(&[("type", "bottom".into())]))
    } else if pick < 55 {
        let facing = rng.choose(&["north", "south", "east", "west"]).to_string();
        (shaped(BlockForm::Stairs, rng), state(&[("facing", facing), ("half", "bottom".into())]))
    } else {
        (None, None)
    };
    match id {
        Some(id) => Block::new(id, st, None),
        None => {
            let pick = *rng.choose(&["minecraft:coal_block", "minecraft:blackstone", "minecraft:gravel", "minecraft:cobbled_deepslate"]);
            Block::from_id(pick.into())
        }
    }
}

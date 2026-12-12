//! Roof finishes, both optional and off by default (a plain roof is unchanged):
//!
//! - **Course shading** ([`RoofGradient::Courses`]): the courses darken
//!   towards the eaves, a step at a time down the roof material's `darker`
//!   chain (up to [`COURSE_STEPS`] steps), with ragged edges between them.
//!   Meant for roof blends whose darker steps are the same blocks re-weighted
//!   (`data/materials/roof/`: oak shingles take more jungle towards the eaves),
//!   so the shift is a few hundredths of OKLab and reads as one roof, the way
//!   the roofs of GDMC submission 10 do. A material with no `darker` link keeps
//!   its one shade.
//! - **Weathering** ([`weather_roof`]): moss carpet on the lower courses and on
//!   slopes facing north and east, where a roof stays damp; on the wettest
//!   cells the block itself takes the material's `wetter` step, on the most
//!   worn its `more_worn` step, when the material has one. Scaled by the house's
//!   weathering age, so `--weathering none` grows nothing.
//!
//! Both read the surface from the cells the roof placed and draw from their own
//! house-seed streams, so turning one on leaves every other decision as it was.

use noise::{NoiseFn, Perlin};
use serde::{Deserialize, Serialize};

use crate::generator::buildings_v2::pipeline::BuildCtx;
use crate::generator::buildings_v2::HouseSeed;
use crate::generator::materials::{Material, MaterialFeature, MaterialId, MaterialRole};
use crate::geometry::Point3D;
use crate::minecraft::{Block, BlockForm};
use crate::util::{HashMap, HashSet};

/// How a roof's surface is shaded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoofGradient {
    /// One shade (the material's own, blended as it is).
    #[default]
    None,
    /// Darker courses towards the eaves, along the material's `darker` chain.
    Courses,
}

/// How many `darker` steps the eaves courses walk at most.
pub const COURSE_STEPS: usize = 2;
/// Ragged edge between course shades: share of the roof height.
const COURSE_JITTER: f32 = 0.1;

/// Moss: noise, plus the lowest courses and the shaded slopes.
const MOSS_FREQ: f64 = 1.0 / 5.0;
const MOSS_NOISE: f32 = 0.5;
const MOSS_LOW: f32 = 0.35;
const MOSS_NORTH: f32 = 0.25;
const MOSS_EAST: f32 = 0.1;
const MOSS_SOUTH: f32 = -0.15;
/// Carpet from here, the material's `wetter` step from `WET_SWAP`.
const MOSS_AT: f32 = 0.26;
const WET_SWAP: f32 = 0.5;
const WEAR_FREQ: f64 = 1.0 / 6.0;
const WEAR_AT: f32 = 0.55;

/// The roof surface: every recorded roof cell whose block is a form of the
/// palette's primary roof material, with that form.
fn surface(ctx: &BuildCtx<'_>, roof_cells: &[Point3D]) -> (Option<MaterialId>, Vec<(Point3D, BlockForm)>) {
    let Some(id) = ctx.palette.get_material(MaterialRole::PrimaryRoof).cloned() else { return (None, Vec::new()) };
    let Some(material) = ctx.data.materials.get(&id) else { return (Some(id), Vec::new()) };
    let mut seen: HashSet<Point3D> = HashSet::default();
    let cells = roof_cells
        .iter()
        .filter(|p| seen.insert(**p))
        .filter_map(|&p| {
            let block = ctx.editor.placed_block(p)?;
            material.get_form(&block.id).map(|f| (p, f))
        })
        .collect();
    (Some(id), cells)
}

/// The material and up to [`COURSE_STEPS`] steps down its `darker` chain,
/// lightest first.
fn darker_chain(id: &MaterialId, materials: &HashMap<MaterialId, Material>) -> Vec<MaterialId> {
    let mut chain = vec![id.clone()];
    while chain.len() <= COURSE_STEPS {
        match materials.get(chain.last().unwrap()).and_then(|m| m.less(MaterialFeature::Shade)) {
            Some(n) if materials.contains_key(n) && !chain.contains(n) => chain.push(n.clone()),
            _ => break,
        }
    }
    chain
}

fn hash01(seed: u32, x: i32, y: i32, z: i32) -> f32 {
    let mut h = seed ^ 0x9E37_79B9;
    for v in [x, y, z] {
        h ^= v as u32;
        h = h.wrapping_mul(0x85EB_CA6B);
        h ^= h >> 13;
        h = h.wrapping_mul(0xC2B2_AE35);
        h ^= h >> 16;
    }
    (h & 0xFFFF) as f32 / 65535.0
}

/// Repaint `p` (holding `form` of the roof material) in `material`, keeping its state.
async fn repaint(ctx: &mut BuildCtx<'_>, p: Point3D, form: BlockForm, material: &MaterialId) -> bool {
    let Some(block) = ctx.editor.placed_block(p) else { return false };
    let Some(m) = ctx.data.materials.get(material) else { return false };
    if !m.has_form(&form) {
        return false;
    }
    let Some(id) = m.get_block(&form, &mut *ctx.rng).cloned() else { return false };
    if id == block.id {
        return false;
    }
    ctx.editor.place_block_forced(&Block { id, state: block.state.clone(), data: block.data.clone() }, p).await;
    true
}

/// Shade the roof surface by `gradient`. Returns the blocks repainted.
pub async fn shade_roof(ctx: &mut BuildCtx<'_>, seed: HouseSeed, roof_cells: &[Point3D], gradient: RoofGradient) -> usize {
    if gradient == RoofGradient::None {
        return 0;
    }
    let (Some(id), cells) = surface(ctx, roof_cells) else { return 0 };
    let chain = darker_chain(&id, &ctx.data.materials);
    if chain.len() < 2 || cells.is_empty() {
        return 0;
    }
    let jitter_seed = seed.stream("roof.gradient").next_i64() as u32;
    let lo = cells.iter().map(|(p, _)| p.y).min().unwrap_or(0);
    let hi = cells.iter().map(|(p, _)| p.y).max().unwrap_or(0);
    let span = (hi - lo).max(1) as f32;
    let mut changed = 0;
    for (p, form) in cells {
        // 0 at the eaves, 1 at the ridge; the lowest share of the roof takes
        // the darkest step.
        let t = (p.y - lo) as f32 / span + (hash01(jitter_seed, p.x, p.y, p.z) - 0.5) * 2.0 * COURSE_JITTER;
        let steps = chain.len();
        let idx = steps - 1 - ((t.clamp(0.0, 0.999) * steps as f32) as usize).min(steps - 1);
        if idx != 0 && repaint(ctx, p, form, &chain[idx]).await {
            changed += 1;
        }
    }
    changed
}

/// What [`weather_roof`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct RoofWeatherStats {
    pub moss: u32,
    pub wet: u32,
    pub worn: u32,
}

/// The direction a stair-roof cell's surface faces: opposite its ascent
/// (`facing`). Slabs and blocks face up.
fn slope_bonus(block: &Block) -> f32 {
    let facing = block.state.as_ref().and_then(|s| s.get("facing")).map(String::as_str);
    match facing {
        // Ascends south: the surface looks north.
        Some("south") => MOSS_NORTH,
        Some("west") => MOSS_EAST,
        Some("north") => MOSS_SOUTH,
        _ => 0.0,
    }
}

/// Moss and weathering on the roof surface at the house's weathering `age`
/// (0 grows nothing). Run once the roof is final (after condition damage).
pub async fn weather_roof(ctx: &mut BuildCtx<'_>, seed: HouseSeed, roof_cells: &[Point3D], age: f32) -> RoofWeatherStats {
    let mut stats = RoofWeatherStats::default();
    if age <= 0.0 {
        return stats;
    }
    let (Some(id), cells) = surface(ctx, roof_cells) else { return stats };
    if cells.is_empty() {
        return stats;
    }
    let noise_seed = seed.stream("roof.weathering").next_i64() as u32;
    let noise = Perlin::new(noise_seed);
    let wetter = Material::wetter_ramp(&id, &ctx.data.materials);
    let worn = Material::ramp(&id, &ctx.data.materials);
    let lo = cells.iter().map(|(p, _)| p.y).min().unwrap_or(0);
    let hi = cells.iter().map(|(p, _)| p.y).max().unwrap_or(0);
    let span = (hi - lo).max(1) as f32;
    let roof: HashSet<Point3D> = roof_cells.iter().copied().collect();
    let moss = Block::from_id("minecraft:moss_carpet".into());
    let up = Point3D::new(0, 1, 0);
    for (p, form) in cells {
        let Some(block) = ctx.editor.placed_block(p) else { continue };
        let t = (p.y - lo) as f32 / span;
        let f = MOSS_FREQ;
        let n = noise.get([p.x as f64 * f, p.y as f64 * f * 0.6, p.z as f64 * f]) as f32;
        let jitter = (hash01(noise_seed, p.x, p.y, p.z) - 0.5) * 0.1;
        let wet = age * (MOSS_NOISE * n + MOSS_LOW * (1.0 - t) + slope_bonus(&block)) + jitter;
        if wet >= WET_SWAP && wetter.len() > 1 && repaint(ctx, p, form, &wetter[1]).await {
            stats.wet += 1;
        } else if worn.len() > 1 {
            let f = WEAR_FREQ;
            let w = age * (noise.get([p.x as f64 * f + 71.0, p.y as f64 * f, p.z as f64 * f - 29.0]) as f32 * 0.6 + 0.3) + jitter;
            if w >= WEAR_AT && repaint(ctx, p, form, &worn[1]).await {
                stats.worn += 1;
            }
        }
        // Carpet on top where the cell above is open: not another roof cell,
        // nothing placed there.
        let above = p + up;
        if wet >= MOSS_AT
            && !roof.contains(&above)
            && ctx.editor.placed_block(above).is_none()
        {
            ctx.editor.place_block(&moss, above).await;
            stats.moss += 1;
        }
    }
    stats
}

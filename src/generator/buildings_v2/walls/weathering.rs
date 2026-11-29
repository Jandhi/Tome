//! House weathering: repaints the blocks of a house's exterior shell
//! (foundation, wall fill, frame, roof, veranda, windows) with steps of each
//! block's material ramps, in structured patterns rather than scattered noise.
//! See docs/plans/house_weathering.md.
//!
//! Every shell cell gets two scores:
//!
//! **Wear** (`0..=1`, walks `more_worn`: cracks, grime, stains), the sum of
//! - **baseline**: low-frequency Perlin noise over the whole house (world
//!   coordinates, so a patch carries round a corner). On its own it only
//!   crosses the first threshold in its strongest patches, which gives tall
//!   open walls and roofs some weathering of their own;
//! - **drip**: dirt streaking under every window sill, fading over 2-3 rows
//!   with a soft edge either side, running on into the foundation;
//! - **edge**: a little next to wall ends (posts) and openings.
//!
//! Wear is the same in every climate.
//!
//! **Wetness** (signed, `-1..=1`): the house's base wetness from the biome it
//! stands in (`Climate::base_wetness`: arid houses start dry, tropical ones
//! damp), its own noise, rising damp at the base (only along some stretches of
//! a wall) and a share of the window drips push it wet; height up the house
//! and open sky above push it dry. Wet levels walk a material's `wetter` chain
//! (moss), dry levels its `drier` chain (sun-bleaching).
//!
//! Wetness also rises near water: up to +0.35 at the water's edge
//! (`World::water_distance`), fading to nothing 32 blocks away.
//!
//! Drip and edge alone stay under the first threshold, so they only tip a cell
//! over where the noise beneath is already raised; rising damp in a damp
//! climate or by water can carry a wall's base to the first wet level by
//! itself. Scores are scaled by
//! the house's [`Weathering`] level and cut into [`LEVELS`] levels (wet and dry
//! separately), and each set is smoothed over the shell's 3D neighbours: no
//! cell sits more than one level above a neighbour, and a lone peak or pit
//! takes its neighbours' level. Where they overlap, wet wins (if the material
//! has a `wetter` chain), then wear, then dry.
//!
//! Every shell block is scored (the heat-map renders show them all), but only
//! blocks whose material has a ramp change: glass, logs and wool without a
//! ramp keep their look. A block keeps its shape and state (a stair stays a
//! stair facing the same way); a ramp step without that shape is skipped for a
//! lower one, and two-block things (doors) and signs are never touched.

use noise::{NoiseFn, Perlin};
use serde::{Deserialize, Serialize};

use crate::editor::Editor;
use crate::generator::materials::{Material, MaterialId};
use crate::geometry::Point3D;
use crate::minecraft::{Block, BlockForm, BlockID};
use crate::noise::RNG;
use crate::util::{HashMap, HashSet};

use super::super::pipeline::BuildCtx;
use super::segments::{OpeningKind, WallSegments, segment_cells};

/// How weathered a house is. Heavy by default; `none` builds plain blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weathering {
    /// Plain blocks.
    None,
    Light,
    #[default]
    Heavy,
}

impl Weathering {
    /// Multiplier on the combined score, before the per-house roll
    /// ([`house_age`]).
    pub fn age(self) -> f32 {
        match self {
            Weathering::None => 0.0,
            Weathering::Light => 0.6,
            Weathering::Heavy => 1.0,
        }
    }
}

/// Each house (and garden wall) rolls its own age between this share of its
/// level's and the full value, so neighbours differ: one crisper, one more
/// worn.
const AGE_ROLL_MIN: f32 = 0.75;

/// The age a house weathers at: its level's, scaled by a roll from `seed`
/// in `AGE_ROLL_MIN..=1`.
fn house_age(level: Weathering, seed: u32) -> f32 {
    level.age() * (AGE_ROLL_MIN + (1.0 - AGE_ROLL_MIN) * hash01(seed.wrapping_add(7), 0, 0, 0))
}

/// Levels a score is cut into: clean, worn, weathered, and a rare deep level
/// (heavy grime, mostly at the base) that only ramps of four or more steps
/// show; shorter ramps keep their last step there (see `ramp_index`).
pub const LEVELS: u8 = 4;
/// Score thresholds between the levels.
pub const THRESHOLDS: [f32; (LEVELS - 1) as usize] = [0.38, 0.6, 0.75];

/// Wetness: its own signed noise (frequency and amplitude), the share of the
/// window drips that also wets, and the drying terms: height up the house
/// (ramping in from `DRY_FROM` of the way up to the top) and open sky above.
const WET_FREQ: f64 = 1.0 / 6.0;
const WET_NOISE: f32 = 0.45;
/// Vertical frequency multiplier of the wetness noise: above 1, patches run
/// wider than tall (damp and bleached patches, not storey-high stripes).
const WET_Y_STRETCH: f64 = 1.6;
const DRIP_WET_SHARE: f32 = 0.75;
/// Water nearby: wetness gained at the water's edge, fading to nothing by
/// `WATER_RANGE` blocks away along a smooth curve (most of it within the
/// first third). Read from `World::water_distance`, per cell, so the side of
/// a house facing a river is the damper one.
const WATER_WET: f32 = 0.35;
const WATER_RANGE: f32 = 32.0;

/// The water term for a column `d` blocks from the nearest water.
fn water_wetness(d: u16) -> f32 {
    let t = (1.0 - d as f32 / WATER_RANGE).clamp(0.0, 1.0);
    WATER_WET * t * t
}

/// How strongly the biome's base wetness scales rising damp and the wet share
/// of drips: `1 + MOISTURE_CLIMATE * base` (arid -0.2 -> 0.4x, tropical
/// +0.15 -> 1.45x).
const MOISTURE_CLIMATE: f32 = 3.0;
const DRY_HEIGHT: f32 = 0.12;
const DRY_FROM: f32 = 0.5;
const DRY_SKY: f32 = 0.06;
/// Wetness of a cell rain falls straight onto (a ruin's floors and wall tops
/// once its roof is gone), in place of the open-sky drying.
const RAIN_WET: f32 = 0.35;

/// Baseline noise: frequency (per block, stretched vertically so patches run
/// a little taller than wide), the noise band it ramps over, and its ceiling.
/// The ceiling sits above the first threshold, so only the strongest patches
/// show on their own.
const BASELINE_FREQ: f64 = 1.0 / 5.5;
const BASELINE_LO: f32 = -0.15;
const BASELINE_HI: f32 = 0.75;
const BASELINE_MAX: f32 = 0.48;

/// Drip boost (wear: dirt streaking) under every window sill; it fades over 2
/// or 3 rows (rolled per window) and over 2 columns either side of its core.
const DRIP_WEIGHT: f32 = 0.33;

/// Rising damp (wetness): rows above the ground floor's surface it reaches
/// (varies along the wall between these), and its weight.
const DAMP_ROWS_MIN: f32 = 1.0;
const DAMP_ROWS_MAX: f32 = 2.6;
const DAMP_FREQ: f64 = 1.0 / 5.0;
const DAMP_WEIGHT: f32 = 0.4;
/// Damp only shows along some stretches of a wall: a second low-frequency
/// noise gates it, ramping in over this band (about half of all columns stay
/// dry).
const DAMP_PATCH_FREQ: f64 = 1.0 / 6.0;
const DAMP_PATCH_LO: f32 = 0.05;
const DAMP_PATCH_HI: f32 = 0.35;

/// Edge boost next to wall ends and openings, fading over this many cells.
const EDGE_CELLS: f32 = 1.5;
const EDGE_WEIGHT: f32 = 0.12;

/// Extra wear and wetness for a freestanding wall (a garden wall): no eaves
/// shelter it, so rain reaches both faces and its top. Under one level's
/// width, like every boost.
pub const FREESTANDING_EXPOSURE: f32 = 0.15;

/// Per-cell jitter on the score, smaller than any level's width so it can only
/// rag a boundary, never skip a level by itself.
const JITTER: f32 = 0.04;

/// Counts over every shell cell, for checking the pattern.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeatheringStats {
    /// Cells per wear level, clean first.
    pub levels: [u32; LEVELS as usize],
    /// Neighbouring cells more than one level apart (wear, wet and dry levels).
    pub skips: u32,
    /// Lone peaks or pits (see `is_lone`; wear, wet and dry levels).
    pub isolated: u32,
    /// Blocks actually changed (the rest have no ramp, or are clean).
    pub changed: u32,
    /// Of those, blocks bleached (walked along their `drier` chain).
    pub bleached: u32,
    /// Of those, blocks gone damp (walked along their `wetter` chain).
    pub wetted: u32,
}

/// One shell cell's scores, for heat-map renders.
#[derive(Debug, Clone, Copy)]
pub struct CellScore {
    /// Build-area local.
    pub pos: Point3D,
    /// Wear (`more_worn`) score, `0..=1`, before levelling and smoothing.
    pub wear: f32,
    /// Wetness, `-1..=1`: above zero towards `wetter`, below towards `drier`.
    pub wet: f32,
    /// Which smoothed level won at this cell, by the same rule the pass swaps
    /// blocks with (wet if the material can go damp, then wear, then dry); for
    /// a block with no ramp at all, by the levels alone.
    pub shown: Shown,
}

/// The weathering that won at a cell, and its smoothed level (`1..LEVELS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Clean,
    Wear(u8),
    Wet(u8),
    Dry(u8),
}

/// What the pass did: the pattern counts and every shell cell's scores.
#[derive(Debug, Clone, Default)]
pub struct WeatheringOutput {
    pub stats: WeatheringStats,
    pub scores: Vec<CellScore>,
}

const NEIGHBOURS: [Point3D; 6] = [
    Point3D { x: 1, y: 0, z: 0 },
    Point3D { x: -1, y: 0, z: 0 },
    Point3D { x: 0, y: 1, z: 0 },
    Point3D { x: 0, y: -1, z: 0 },
    Point3D { x: 0, y: 0, z: 1 },
    Point3D { x: 0, y: 0, z: -1 },
];

/// The shell's levels, smoothed over 3D neighbours.
struct Levels {
    /// Shell cells in a fixed order (sorted), for deterministic passes.
    cells: Vec<Point3D>,
    level: HashMap<Point3D, u8>,
}

impl Levels {
    fn neighbours(&self, p: Point3D) -> impl Iterator<Item = u8> + '_ {
        NEIGHBOURS.iter().filter_map(move |d| self.level.get(&(p + *d)).copied())
    }

    /// Lower every cell to at most one level above its lowest neighbour, until
    /// stable. Lowering (rather than raising) keeps weathering from spreading.
    fn remove_skips(&mut self) {
        loop {
            let mut changed = false;
            for i in 0..self.cells.len() {
                let p = self.cells[i];
                let level = self.level[&p];
                if let Some(limit) = self.neighbours(p).map(|n| n + 1).min() {
                    if level > limit {
                        self.level.insert(p, limit);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// A lone cell (see [`is_lone`]) takes its neighbours' most common level,
    /// the one nearest its own on a tie. Returns whether anything changed.
    fn despeckle(&mut self) -> bool {
        let mut changed = false;
        for i in 0..self.cells.len() {
            let p = self.cells[i];
            let level = self.level[&p];
            let ns: Vec<u8> = self.neighbours(p).collect();
            if !is_lone(level, &ns) {
                continue;
            }
            let pick = (0..LEVELS)
                .max_by_key(|&l| (ns.iter().filter(|&&n| n == l).count(), std::cmp::Reverse(l.abs_diff(level))))
                .unwrap_or(level);
            self.level.insert(p, pick);
            changed = true;
        }
        changed
    }

    /// Alternate the two passes until neither changes anything.
    fn smooth(&mut self) {
        for _ in 0..8 {
            self.remove_skips();
            if !self.despeckle() {
                break;
            }
        }
        self.remove_skips();
    }

    fn stats(&self) -> WeatheringStats {
        let mut s = WeatheringStats::default();
        for &p in &self.cells {
            let level = self.level[&p];
            s.levels[level as usize] += 1;
            // Each pair once: the +x, +y, +z neighbours only.
            for d in [NEIGHBOURS[0], NEIGHBOURS[2], NEIGHBOURS[4]] {
                if self.level.get(&(p + d)).is_some_and(|n| n.abs_diff(level) > 1) {
                    s.skips += 1;
                }
            }
            let ns: Vec<u8> = self.neighbours(p).collect();
            if is_lone(level, &ns) {
                s.isolated += 1;
            }
        }
        s
    }
}

/// A cell is lone (a speck) when it has two or more neighbours and every one
/// is above it, or every one below: a single block poking out of its
/// surroundings. A middle level between a lower and a higher neighbour is a
/// proper gradient step, not a speck.
fn is_lone(level: u8, neighbours: &[u8]) -> bool {
    neighbours.len() >= 2
        && (neighbours.iter().all(|&n| n > level) || neighbours.iter().all(|&n| n < level))
}

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Small deterministic hash of a cell, in `0..1`.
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

/// The boosts that come from the walls' structure, per cell: drips under
/// windows and edge wear by wall ends and openings. Cells off every wall
/// (roofs) get neither.
#[derive(Default)]
struct Boosts {
    drip: HashMap<Point3D, f32>,
    edge: HashMap<Point3D, f32>,
    /// Added to every cell's wear and wetness: how exposed the cells are
    /// beyond a house wall under eaves (0 for a house).
    exposure: f32,
    /// Cells rain falls straight onto (a ruin open to the sky): wetter by
    /// `RAIN_WET` instead of drying under open sky.
    rain: HashSet<Point3D>,
}

impl Boosts {
    fn from_walls(walls: &WallSegments, seed: u32) -> Self {
        let mut b = Boosts::default();
        for seg in &walls.segments {
            let cells = segment_cells(seg);
            let len = cells.len() as i64;
            if len == 0 {
                continue;
            }
            let top = (seg.height + seg.knee) as i64;
            let at = |idx: i64, ry: i64| Point3D::new(cells[idx as usize].x, seg.base_y + ry as i32, cells[idx as usize].y);

            // Edge: Chebyshev distance to the nearest wall end or opening
            // (1 = touching), over the storey's rows plus the beam and sill
            // rows either side.
            for idx in 0..len {
                for ry in -1..=top + 1 {
                    let mut d = (idx.min(len - 1 - idx) + 1) as f32;
                    for o in &seg.openings {
                        let (x0, x1) = (o.offset as i64, (o.offset + o.width) as i64 - 1);
                        let (y0, y1) = (o.y_offset as i64, (o.y_offset + o.height) as i64 - 1);
                        let dx = (x0 - idx).max(idx - x1).max(0);
                        let dy = (y0 - ry).max(ry - y1).max(0);
                        if dx == 0 && dy == 0 {
                            continue; // inside the opening itself
                        }
                        d = d.min(dx.max(dy) as f32);
                    }
                    let edge = EDGE_WEIGHT * (1.0 - (d - 1.0) / EDGE_CELLS).clamp(0.0, 1.0);
                    if edge > 0.0 {
                        let e = b.edge.entry(at(idx, ry)).or_insert(0.0);
                        *e = e.max(edge);
                    }
                }
            }

            // Drip: rows under every window sill, fading over a length rolled
            // per window (2 or 3) and running on below the storey into the
            // foundation, with a soft edge: full under the sill's middle,
            // fading over two columns further out, so the stain grades into
            // the wall instead of standing as a hard column the no-skip pass
            // would flatten.
            for o in seg.openings.iter().filter(|o| matches!(o.kind, OpeningKind::Window(_))) {
                let anchor = cells[o.offset as usize];
                let length = 2 + (hash01(seed, anchor.x, seg.base_y, anchor.y) * 2.0) as i64;
                let centre = o.offset as f32 + (o.width as f32 - 1.0) / 2.0;
                for k in 1..=length {
                    let ry = o.y_offset as i64 - k;
                    let core = if k > 1 { 0.5 } else { o.width as f32 / 2.0 - 0.5 };
                    let fall = 1.0 - (k - 1) as f32 / length as f32;
                    for idx in (o.offset as i64 - 3).max(0)..(o.offset as i64 + o.width as i64 + 3).min(len) {
                        let off = ((idx as f32 - centre).abs() - core).max(0.0);
                        let across = (1.0 - off / 2.0).clamp(0.0, 1.0);
                        let drip = DRIP_WEIGHT * across * fall;
                        if drip > 0.0 {
                            let e = b.drip.entry(at(idx, ry)).or_insert(0.0);
                            *e = e.max(drip);
                        }
                    }
                }
            }
        }
        b
    }
}

/// The per-house inputs to the score.
pub struct WeatherField {
    age: f32,
    seed: u32,
    noise: Perlin,
    /// Floor surface of the ground storey: rising damp is measured from here.
    ground_y: i32,
    /// Per-column ground (lowest cell of the column), used for rising damp in
    /// place of `ground_y` when set: a garden wall on a slope is damp at its
    /// own foot all along.
    column_ground: Option<HashMap<(i32, i32), i32>>,
    /// The biome's base wetness (`Climate::base_wetness`).
    base_wet: f32,
}

impl WeatherField {
    pub fn new(level: Weathering, seed: u32, ground_y: i32, base_wet: f32) -> Self {
        WeatherField { age: level.age(), seed, noise: Perlin::new(seed), ground_y, column_ground: None, base_wet }
    }

    /// The baseline: low-frequency noise everywhere, `0..=BASELINE_MAX`.
    fn baseline(&self, p: Point3D) -> f32 {
        let f = BASELINE_FREQ;
        // Two octaves; the second only roughens the outline.
        let n = self.noise.get([p.x as f64 * f, p.y as f64 * f * 0.75, p.z as f64 * f])
            + 0.35 * self.noise.get([p.x as f64 * f * 2.3 + 17.0, p.y as f64 * f * 1.7, p.z as f64 * f * 2.3 - 9.0]);
        BASELINE_MAX * smoothstep(BASELINE_LO, BASELINE_HI, n as f32)
    }

    /// Rising damp at a cell: by height above the ground floor, reaching a
    /// height that varies along the wall, and only along some stretches.
    fn damp(&self, p: Point3D) -> f32 {
        let f = DAMP_FREQ;
        let n = self.noise.get([p.x as f64 * f + 101.0, 0.5, p.z as f64 * f - 53.0]) as f32;
        let rows = DAMP_ROWS_MIN + (n * 1.4 + 0.5).clamp(0.0, 1.0) * (DAMP_ROWS_MAX - DAMP_ROWS_MIN);
        let f = DAMP_PATCH_FREQ;
        let patch = smoothstep(
            DAMP_PATCH_LO,
            DAMP_PATCH_HI,
            self.noise.get([p.x as f64 * f - 211.0, 7.5, p.z as f64 * f + 89.0]) as f32,
        );
        let ground = self.column_ground.as_ref().and_then(|g| g.get(&(p.x, p.z)).copied()).unwrap_or(self.ground_y);
        let h = (p.y - ground) as f32;
        DAMP_WEIGHT * (1.0 - (h + 0.5) / rows).clamp(0.0, 1.0) * patch
    }

    /// Wear at a cell: baseline noise, edge wear and drip streaking, `0..=1`.
    fn wear(&self, p: Point3D, boosts: &Boosts) -> f32 {
        let raw = self.baseline(p)
            + boosts.exposure
            + boosts.edge.get(&p).copied().unwrap_or(0.0)
            + boosts.drip.get(&p).copied().unwrap_or(0.0);
        let jitter = (hash01(self.seed.wrapping_add(1), p.x, p.y, p.z) - 0.5) * 2.0 * JITTER;
        (self.age * raw.min(1.0) + jitter * self.age.min(1.0)).clamp(0.0, 1.0)
    }

    /// Wetness at a cell, `-1..=1`: the biome's base, signed noise, rising
    /// damp and drips (wet), height and open sky (dry). `top` is the house's
    /// highest cell.
    fn wet(&self, p: Point3D, boosts: &Boosts, top: i32, open_sky: bool, water: f32) -> f32 {
        let f = WET_FREQ;
        let n = self.noise.get([p.x as f64 * f - 377.0, p.y as f64 * f * WET_Y_STRETCH + 41.0, p.z as f64 * f + 263.0]) as f32;
        let frac = (p.y - self.ground_y) as f32 / ((top - self.ground_y).max(1) as f32);
        // Water from the ground and the sills scales with the climate too: an
        // arid house's base barely gets damp, a jungle house's soaks.
        let base = self.base_wet + water;
        let moisture = (1.0 + MOISTURE_CLIMATE * base).clamp(0.0, 2.0);
        let raw = base
            + boosts.exposure
            + WET_NOISE * n
            + moisture * (self.damp(p) + DRIP_WET_SHARE * boosts.drip.get(&p).copied().unwrap_or(0.0))
            - DRY_HEIGHT * smoothstep(DRY_FROM, 1.0, frac)
            + if boosts.rain.contains(&p) { RAIN_WET } else if open_sky { -DRY_SKY } else { 0.0 };
        let jitter = (hash01(self.seed.wrapping_add(4), p.x, p.y, p.z) - 0.5) * 2.0 * JITTER;
        (self.age * raw.clamp(-1.0, 1.0) + jitter * self.age.min(1.0)).clamp(-1.0, 1.0)
    }

    /// Score every shell cell for wear and wetness, then level and smooth
    /// wear, wet and dry separately: `(wear, wet, dry, scores)`.
    fn levels(&self, shell: &[Point3D], boosts: &Boosts, water: &dyn Fn(Point3D) -> f32) -> (Levels, Levels, Levels, Vec<CellScore>) {
        let mut cells = shell.to_vec();
        cells.sort_by_key(|p| (p.x, p.y, p.z));
        cells.dedup();
        let set: HashSet<Point3D> = cells.iter().copied().collect();
        let top = cells.iter().map(|p| p.y).max().unwrap_or(self.ground_y);
        let up = Point3D::new(0, 1, 0);
        let scores: Vec<CellScore> = cells
            .iter()
            .map(|&p| CellScore {
                pos: p,
                wear: self.wear(p, boosts),
                wet: self.wet(p, boosts, top, !set.contains(&(p + up)), water(p)),
                shown: Shown::Clean,
            })
            .collect();
        let cut = |s: f32| THRESHOLDS.iter().filter(|&&t| s >= t).count() as u8;
        let levels = |f: &dyn Fn(&CellScore) -> f32| {
            let mut l = Levels { cells: cells.clone(), level: scores.iter().map(|c| (c.pos, cut(f(c)))).collect() };
            l.smooth();
            l
        };
        let wear = levels(&|c| c.wear);
        let wet = levels(&|c| c.wet);
        let dry = levels(&|c| -c.wet);
        (wear, wet, dry, scores)
    }
}

/// The darkening step for a level on a ramp of `len` steps: one step per
/// level as far as the ramp goes (a three-step ramp keeps its last step at the
/// deep level), and a two-step ramp only takes its weathered step from the
/// weathered level up, so it stays rare.
fn ramp_index(level: u8, len: usize) -> usize {
    let steps = len.saturating_sub(1);
    if steps >= 2 {
        (level as usize).min(steps)
    } else if level >= 2 {
        steps
    } else {
        0
    }
}

/// The wet or dry step for a level: one step per level as far as the
/// `wetter` / `drier` chain goes, so even a two-step chain shows from the
/// first level.
fn moisture_index(level: u8, len: usize) -> usize {
    (level as usize).min(len.saturating_sub(1))
}

/// Forms weathering may swap: single blocks whose shape a ramp step keeps.
/// Doors are two blocks (halves could end up different materials), signs and
/// shelves carry text or items.
fn swappable(form: BlockForm) -> bool {
    matches!(
        form,
        BlockForm::Block
            | BlockForm::Stairs
            | BlockForm::Slab
            | BlockForm::Wall
            | BlockForm::Fence
            | BlockForm::FenceGate
            | BlockForm::Pillar
            | BlockForm::Trapdoor
            | BlockForm::Button
            | BlockForm::PressurePlate
            | BlockForm::Chiseled
            | BlockForm::Wood
            | BlockForm::Log
    )
}

/// A weatherable block's material: its wear (`more_worn`), wet (`wetter`) and
/// dry (`drier`) ramps, each starting at the material itself, and the block's
/// form.
#[derive(Clone)]
struct Ramps {
    wear: Vec<MaterialId>,
    wet: Vec<MaterialId>,
    dry: Vec<MaterialId>,
    form: BlockForm,
}

/// Which material a placed block belongs to and in what form, for the ones
/// that weather: the first material (by id) holding the block that has a
/// ramp of more than one step either way. Cached per block id.
struct RampIndex<'a> {
    materials: &'a HashMap<MaterialId, Material>,
    ids: Vec<&'a MaterialId>,
    cache: HashMap<BlockID, Option<Ramps>>,
}

impl<'a> RampIndex<'a> {
    fn new(materials: &'a HashMap<MaterialId, Material>) -> Self {
        let mut ids: Vec<&MaterialId> = materials.keys().collect();
        ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        RampIndex { materials, ids, cache: HashMap::default() }
    }

    fn lookup(&mut self, id: &BlockID) -> Option<Ramps> {
        if !self.cache.contains_key(id) {
            let found = self.ids.iter().find_map(|mid| {
                let form = self.materials[*mid].get_form(id)?;
                let wear = Material::ramp(mid, self.materials);
                let wet = Material::wetter_ramp(mid, self.materials);
                let dry = Material::drier_ramp(mid, self.materials);
                ((wear.len() > 1 || wet.len() > 1 || dry.len() > 1) && swappable(form))
                    .then_some(Ramps { wear, wet, dry, form })
            });
            self.cache.insert(id.clone(), found);
        }
        self.cache[id].clone()
    }
}

/// Weather the house's exterior `shell` (build-area local cells placed by its
/// foundation, walls, frame, roof, veranda and openings), starting from the
/// biome's `base_wet` (`Climate::base_wetness`). `scale` multiplies the
/// house's age (its condition: 1 for an aged house); `rained` are cells rain
/// falls straight onto (a ruin's), which come out wetter. Returns the pattern
/// counts and every shell cell's scores.
pub async fn weather_house(
    ctx: &mut BuildCtx<'_>,
    walls: &WallSegments,
    level: Weathering,
    scale: f32,
    base_wet: f32,
    shell: &[Point3D],
    rained: &HashSet<Point3D>,
) -> WeatheringOutput {
    if level == Weathering::None {
        return WeatheringOutput::default();
    }
    let Some(ground_y) = walls.segments_on_floor(0).map(|s| s.base_y).min() else {
        return WeatheringOutput::default();
    };
    let seed = ctx.rng.next_i64() as u32;
    let mut boosts = Boosts::from_walls(walls, seed);
    boosts.rain = rained.clone();
    let editor: &Editor = &*ctx.editor;
    let field = WeatherField { age: house_age(level, seed) * scale, ..WeatherField::new(level, seed, ground_y, base_wet) };
    weather(editor, &ctx.data.materials, &mut *ctx.rng, field, &boosts, shell).await
}

/// Weather any placed `cells` (build-area local) that aren't a house, such as
/// a garden wall, with the same wear and wetness field as [`weather_house`]
/// but without its window and edge boosts. `exposure` is added to every
/// cell's wear and wetness: [`FREESTANDING_EXPOSURE`] for a wall with no eaves
/// over it, 0 for something as sheltered as a house wall. Rising damp is measured from each
/// column's lowest cell (the wall's own foot, along a slope too). `seed`
/// fixes the noise; draws come from `rng`. Returns the pattern counts and
/// every cell's scores.
pub async fn weather_cells(
    editor: &Editor,
    materials: &HashMap<MaterialId, Material>,
    rng: &mut RNG,
    seed: u32,
    level: Weathering,
    base_wet: f32,
    exposure: f32,
    cells: &[Point3D],
) -> WeatheringOutput {
    let Some(ground_y) = cells.iter().map(|p| p.y).min() else {
        return WeatheringOutput::default();
    };
    if level == Weathering::None {
        return WeatheringOutput::default();
    }
    let mut column_ground: HashMap<(i32, i32), i32> = HashMap::default();
    for p in cells {
        let g = column_ground.entry((p.x, p.z)).or_insert(p.y);
        *g = (*g).min(p.y);
    }
    let field = WeatherField {
        age: house_age(level, seed),
        column_ground: Some(column_ground),
        ..WeatherField::new(level, seed, ground_y, base_wet)
    };
    weather(editor, materials, rng, field, &Boosts { exposure, ..Default::default() }, cells).await
}

/// The shared pass: score `shell`, level and smooth, then swap each block
/// along the ramp its levels pick.
async fn weather(
    editor: &Editor,
    materials: &HashMap<MaterialId, Material>,
    rng: &mut RNG,
    field: WeatherField,
    boosts: &Boosts,
    shell: &[Point3D],
) -> WeatheringOutput {
    let mut out = WeatheringOutput::default();
    // Air (cut openings, cleared headroom) isn't part of the shell.
    let shell: Vec<Point3D> = shell
        .iter()
        .copied()
        .filter(|&p| editor.placed_block(p).is_some_and(|b| !b.id.is_air()))
        .collect();
    let world = editor.world();
    let water = |p: Point3D| world.water_distance(crate::geometry::Point2D::new(p.x, p.z)).map_or(0.0, water_wetness);
    let (wear, wet, dry, mut scores) = field.levels(&shell, boosts, &water);
    // Pattern counts: levels by wear; skips and lone blocks over all three
    // level sets.
    out.stats = wear.stats();
    for s in [wet.stats(), dry.stats()] {
        out.stats.skips += s.skips;
        out.stats.isolated += s.isolated;
    }

    let mut index = RampIndex::new(materials);
    // `scores` and `wear.cells` are both sorted by position, one per cell.
    for (score, &p) in scores.iter_mut().zip(&wear.cells) {
        debug_assert_eq!(score.pos, p);
        let (w, m, d) = (wear.level[&p], wet.level[&p], dry.level[&p]);
        if w == 0 && m == 0 && d == 0 {
            continue;
        }
        let Some(block) = editor.placed_block(p) else { continue };
        let ramps = index.lookup(&block.id);
        let can = |r: fn(&Ramps) -> usize| ramps.as_ref().map_or(true, |x| r(x) > 1);
        // Wet wins where the material can go damp, then wear, then dry.
        score.shown = if m > 0 && can(|r| r.wet.len()) {
            Shown::Wet(m)
        } else if w > 0 && can(|r| r.wear.len()) {
            Shown::Wear(w)
        } else if w == 0 && d > 0 && can(|r| r.dry.len()) {
            Shown::Dry(d)
        } else {
            Shown::Clean
        };
        let Some(ramps) = ramps else { continue };
        let (ramp, target) = match score.shown {
            Shown::Wet(l) => (&ramps.wet, moisture_index(l, ramps.wet.len())),
            Shown::Wear(l) => (&ramps.wear, ramp_index(l, ramps.wear.len())),
            Shown::Dry(l) => (&ramps.dry, moisture_index(l, ramps.dry.len())),
            Shown::Clean => continue,
        };
        // The highest step at or below the level's that has this shape.
        let Some(step) = (1..=target).rev().map(|i| &ramp[i]).find(|m| materials[*m].has_form(&ramps.form)) else {
            continue;
        };
        let Some(id) = materials[step].get_block(&ramps.form, &mut *rng).cloned() else { continue };
        if id == block.id {
            continue;
        }
        editor.place_block_forced(&Block { id, state: block.state.clone(), data: block.data.clone() }, p).await;
        out.stats.changed += 1;
        out.stats.bleached += u32::from(matches!(score.shown, Shown::Dry(_)));
        out.stats.wetted += u32::from(matches!(score.shown, Shown::Wet(_)));
    }
    out.scores = scores;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Cardinal, Point2D};
    use crate::generator::buildings_v2::walls::{Opening, WallSegment, WindowStyle};

    /// A straight wall along x with one window, and its shell: every cell of
    /// its four rows, minus the window.
    fn wall(len: i32, window_width: u32) -> (WallSegments, Vec<Point3D>) {
        let window = Opening { kind: OpeningKind::Window(WindowStyle::Wide), offset: 2, width: window_width, height: 2, y_offset: 1 };
        let seg = WallSegment {
            start: Point2D::new(0, 0),
            end: Point2D::new(len - 1, 0),
            extra_start: None,
            extra_end: None,
            facing: Cardinal::South,
            floor: 0,
            base_y: 64,
            height: 4,
            knee: 0,
            length: len,
            openings: vec![window],
        };
        let shell = (0..len)
            .flat_map(|x| (0..4).map(move |r| (x, r)))
            .filter(|&(x, r)| !(x >= 2 && x < 2 + window_width as i32 && (1..3).contains(&r)))
            .map(|(x, r)| Point3D::new(x, 64 + r, 0))
            .collect();
        (WallSegments { segments: vec![seg] }, shell)
    }

    #[test]
    fn ramp_index_spreads_levels_over_any_ramp() {
        assert_eq!((0..4).map(|l| ramp_index(l, 4)).collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert_eq!((0..4).map(|l| ramp_index(l, 3)).collect::<Vec<_>>(), [0, 1, 2, 2]);
        assert_eq!((0..4).map(|l| ramp_index(l, 2)).collect::<Vec<_>>(), [0, 0, 1, 1]);
        assert_eq!((0..4).map(|l| ramp_index(l, 1)).collect::<Vec<_>>(), [0, 0, 0, 0]);
        assert_eq!((0..4).map(|l| moisture_index(l, 2)).collect::<Vec<_>>(), [0, 1, 1, 1]);
    }

    #[test]
    fn none_leaves_walls_clean() {
        let (walls, shell) = wall(12, 2);
        let field = WeatherField::new(Weathering::None, 7, 64, -0.2);
        let (wear, wet, dry, _) = field.levels(&shell, &Boosts::from_walls(&walls, 7), &|_| 0.0);
        for l in [wear, wet, dry] {
            assert_eq!(l.stats().levels[0] as usize, l.cells.len());
        }
    }

    #[test]
    fn heavy_walls_have_no_skips_or_lone_cells() {
        let mut total = [0u32; LEVELS as usize];
        for seed in 0..300u32 {
            let (walls, shell) = wall(5 + (seed % 14) as i32, 1 + seed % 2);
            for level in [Weathering::Light, Weathering::Heavy] {
                let field = WeatherField::new(level, seed, 64, 0.0);
                let (wear, wet, dry, _) = field.levels(&shell, &Boosts::from_walls(&walls, seed), &|_| 0.0);
                for s in [wear.stats(), wet.stats(), dry.stats()] {
                    assert_eq!(s.skips, 0, "seed {seed} {level:?}: {s:?}");
                    assert_eq!(s.isolated, 0, "seed {seed} {level:?}: {s:?}");
                }
                let s = wear.stats();
                for k in 0..LEVELS as usize {
                    total[k] += s.levels[k];
                }
            }
        }
        // Clean stays the majority and each deeper level is rarer.
        let [a, b, c, d] = total;
        assert!(a > b && b > c && c >= d && c > 0, "{total:?}");
    }

    #[test]
    fn windows_raise_the_cells_under_them() {
        // Averaged over many seeds, the cell under a sill scores higher than
        // the same row away from any window.
        let (mut under, mut away) = (0.0f32, 0.0f32);
        for seed in 0..200u32 {
            let (walls, shell) = wall(16, 1);
            let (_, _, _, scores) = WeatherField::new(Weathering::Heavy, seed, 64, 0.0).levels(&shell, &Boosts::from_walls(&walls, seed), &|_| 0.0);
            let at = |x: i32| scores.iter().find(|c| c.pos.x == x && c.pos.y == 64).unwrap().wear;
            under += at(2);
            away += at(10);
        }
        assert!(under > away + 0.1 * 200.0, "under {under} vs away {away}");
    }

    #[test]
    fn drying_rises_towards_the_top() {
        // Averaged over many seeds, the wall's top row is drier than its
        // bottom row (damp at the base, height and sky at the top).
        let (mut top, mut bottom) = (0.0f32, 0.0f32);
        for seed in 0..200u32 {
            let (walls, shell) = wall(16, 1);
            let (_, _, _, scores) = WeatherField::new(Weathering::Heavy, seed, 64, 0.0).levels(&shell, &Boosts::from_walls(&walls, seed), &|_| 0.0);
            let row = |y: i32| scores.iter().filter(|c| c.pos.y == y).map(|c| c.wet).sum::<f32>();
            top += row(67);
            bottom += row(64);
        }
        assert!(top < bottom, "top {top} vs bottom {bottom}");
    }

    #[test]
    fn climate_moves_wet_and_dry_but_not_wear() {
        // The same walls in an arid and a tropical biome: identical wear,
        // more dry cells in the arid one, more wet cells in the tropical one.
        let count = |base: f32| {
            let (mut wear, mut wet, mut dry) = ([0u32; LEVELS as usize], 0u32, 0u32);
            for seed in 0..200u32 {
                let (walls, shell) = wall(16, 1);
                let (w, m, d, _) = WeatherField::new(Weathering::Heavy, seed, 64, base).levels(&shell, &Boosts::from_walls(&walls, seed), &|_| 0.0);
                let (ws, ms, ds) = (w.stats(), m.stats(), d.stats());
                for k in 0..LEVELS as usize {
                    wear[k] += ws.levels[k];
                }
                wet += ms.levels[1..].iter().sum::<u32>();
                dry += ds.levels[1..].iter().sum::<u32>();
            }
            (wear, wet, dry)
        };
        let (arid_wear, arid_wet, arid_dry) = count(-0.2);
        let (trop_wear, trop_wet, trop_dry) = count(0.15);
        assert_eq!(arid_wear, trop_wear);
        assert!(arid_dry > trop_dry && trop_wet > arid_wet, "arid wet {arid_wet} dry {arid_dry}; tropical wet {trop_wet} dry {trop_dry}");
    }

    #[test]
    fn water_nearby_wets_and_fades() {
        assert!((water_wetness(0) - WATER_WET).abs() < 1e-6);
        assert!(water_wetness(4) > water_wetness(12));
        assert_eq!(water_wetness(WATER_RANGE as u16), 0.0);
        assert_eq!(water_wetness(200), 0.0);
        // The same walls by a river come out wetter than inland, wear unchanged.
        let (mut inland, mut river) = (0u32, 0u32);
        for seed in 0..200u32 {
            let (walls, shell) = wall(16, 1);
            let field = WeatherField::new(Weathering::Heavy, seed, 64, 0.0);
            let boosts = Boosts::from_walls(&walls, seed);
            let (w0, m0, _, _) = field.levels(&shell, &boosts, &|_| 0.0);
            let (w1, m1, _, _) = field.levels(&shell, &boosts, &|_| water_wetness(2));
            assert_eq!(w0.stats().levels, w1.stats().levels);
            inland += m0.stats().levels[1..].iter().sum::<u32>();
            river += m1.stats().levels[1..].iter().sum::<u32>();
        }
        assert!(river > inland, "river {river} vs inland {inland}");
    }
}

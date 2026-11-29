//! Wall weathering: repaints the infill of each wall with steps of its
//! material's weathering ramp (`Material::ramp`, the `more_worn` chain), in
//! structured patterns rather than scattered noise. See
//! docs/plans/house_weathering.md.
//!
//! Each infill cell gets a score in `0..=1` from the house's structure:
//! - **base**: rising damp and splash at the ground floor's first rows, only
//!   along some stretches of a wall (limited, not a band along every base);
//! - **edge**: wear within a couple of blocks of a wall end or an opening;
//! - **drip**: a stain running down from under each window sill;
//! - **blob**: a few large patches from low-frequency noise (world coordinates,
//!   so a patch carries round a corner);
//!
//! combined as a soft union and scaled by the house's [`Weathering`] level. The
//! score is cut into [`LEVELS`] levels, then two passes keep it from reading as
//! splatter: no cell sits more than one level above a neighbour (except drip
//! stains, which are allowed the contrast), and a lone cell unlike all its
//! neighbours takes theirs. A level maps onto a ramp of any length, so a
//! two-step ramp only takes its weathered step at the top level.
//!
//! Runs after windows are known and before openings are cut, and repaints only
//! infill cells nothing else has covered since (frame, roof, veranda).

use noise::{NoiseFn, Perlin};
use serde::{Deserialize, Serialize};

use crate::editor::Editor;
use crate::generator::materials::{Material, MaterialId, Placer};
use crate::geometry::{Point2D, Point3D};
use crate::minecraft::BlockForm;
use crate::util::{HashMap, HashSet};

use super::super::pipeline::BuildCtx;
use super::infill::WallInfill;
use super::segments::{OpeningKind, WallSegment, WallSegments, is_inside_opening, segment_cells};

/// How weathered a house's walls are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weathering {
    /// Plain infill (the default until the look is signed off).
    #[default]
    None,
    Light,
    Heavy,
}

impl Weathering {
    /// Multiplier on the combined score.
    pub fn age(self) -> f32 {
        match self {
            Weathering::None => 0.0,
            Weathering::Light => 0.6,
            Weathering::Heavy => 1.0,
        }
    }
}

/// Levels a score is cut into: clean, worn, most weathered.
pub const LEVELS: u8 = 3;
/// Score thresholds between the levels.
const THRESHOLDS: [f32; (LEVELS - 1) as usize] = [0.38, 0.68];

/// Rows above the ground floor's surface that rising damp reaches: varies
/// along the wall between these (low-frequency noise), so the damp line
/// undulates instead of reading as one more stripe.
const DAMP_ROWS_MIN: f32 = 1.0;
const DAMP_ROWS_MAX: f32 = 2.6;
const DAMP_FREQ: f64 = 1.0 / 5.0;
/// Rising damp only shows along some stretches of a wall, not the whole base:
/// a second low-frequency noise gates it, ramping in over this band (about
/// half of all columns stay dry).
const DAMP_PATCH_FREQ: f64 = 1.0 / 6.0;
const DAMP_PATCH_LO: f32 = 0.05;
const DAMP_PATCH_HI: f32 = 0.35;
/// Cells from a wall end or opening over which edge wear fades out.
const EDGE_CELLS: f32 = 1.5;
const EDGE_WEIGHT: f32 = 0.22;
const DRIP_WEIGHT: f32 = 0.85;
/// Blob noise: frequency (per block) and the noise band that ramps 0 -> 1.
const BLOB_FREQ: f64 = 1.0 / 7.0;
const BLOB_LO: f32 = 0.38;
const BLOB_HI: f32 = 0.68;
/// Per-cell jitter on the score, smaller than any level's width so it can only
/// rag a boundary, never skip a level by itself.
const JITTER: f32 = 0.04;

/// Counts over every weathered cell, for checking the pattern.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeatheringStats {
    /// Cells per level, clean first.
    pub levels: [u32; LEVELS as usize],
    /// Neighbouring cells more than one level apart, drip stains excluded.
    pub skips: u32,
    /// Cells unlike every neighbour (drip stains excluded).
    pub isolated: u32,
}

impl WeatheringStats {
    fn add(&mut self, o: &WeatheringStats) {
        for (a, b) in self.levels.iter_mut().zip(o.levels) {
            *a += b;
        }
        self.skips += o.skips;
        self.isolated += o.isolated;
    }
}

/// One wall's grid of levels, `[idx][ry]`; `None` where nothing is weathered
/// (openings, timber beams, rows that aren't infill).
struct Grid {
    levels: Vec<Vec<Option<u8>>>,
    /// Drip-stain cells, exempt from the smoothing passes.
    accent: Vec<Vec<bool>>,
}

impl Grid {
    fn get(&self, i: i64, r: i64) -> Option<u8> {
        if i < 0 || r < 0 {
            return None;
        }
        *self.levels.get(i as usize)?.get(r as usize)?
    }

    fn neighbours(&self, i: usize, r: usize) -> impl Iterator<Item = u8> + '_ {
        let (i, r) = (i as i64, r as i64);
        [(i - 1, r), (i + 1, r), (i, r - 1), (i, r + 1)].into_iter().filter_map(move |(a, b)| self.get(a, b))
    }

    /// Lower every cell to at most one level above its lowest neighbour, until
    /// stable. Lowering (rather than raising) keeps the weathered area from
    /// spreading.
    fn remove_skips(&mut self) {
        loop {
            let mut changed = false;
            for i in 0..self.levels.len() {
                for r in 0..self.levels[i].len() {
                    let Some(level) = self.levels[i][r] else { continue };
                    if self.accent[i][r] {
                        continue;
                    }
                    let limit = self
                        .neighbours(i, r)
                        .zip(self.neighbour_accents(i, r))
                        .filter(|(_, acc)| !acc)
                        .map(|(n, _)| n + 1)
                        .min();
                    if let Some(limit) = limit {
                        if level > limit {
                            self.levels[i][r] = Some(limit);
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn neighbour_accents(&self, i: usize, r: usize) -> impl Iterator<Item = bool> + '_ {
        let (i, r) = (i as i64, r as i64);
        [(i - 1, r), (i + 1, r), (i, r - 1), (i, r + 1)].into_iter().filter_map(move |(a, b)| {
            self.get(a, b)?;
            Some(self.accent[a as usize][b as usize])
        })
    }

    /// A lone cell (see [`is_lone`]) takes its neighbours' most common level,
    /// the one nearest its own on a tie. Returns whether anything changed.
    fn despeckle(&mut self) -> bool {
        let mut changed = false;
        for i in 0..self.levels.len() {
            for r in 0..self.levels[i].len() {
                let Some(level) = self.levels[i][r] else { continue };
                if self.accent[i][r] {
                    continue;
                }
                let ns: Vec<u8> = self.neighbours(i, r).collect();
                if !is_lone(level, &ns) {
                    continue;
                }
                let pick = (0..LEVELS)
                    .max_by_key(|&l| (ns.iter().filter(|&&n| n == l).count(), std::cmp::Reverse(l.abs_diff(level))))
                    .unwrap_or(level);
                self.levels[i][r] = Some(pick);
                changed = true;
            }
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
        for i in 0..self.levels.len() {
            for r in 0..self.levels[i].len() {
                let Some(level) = self.levels[i][r] else { continue };
                s.levels[level as usize] += 1;
                if self.accent[i][r] {
                    continue;
                }
                // Count each skip once: right and up neighbours only.
                for (a, b) in [(i as i64 + 1, r as i64), (i as i64, r as i64 + 1)] {
                    if let Some(n) = self.get(a, b) {
                        if !self.accent[a as usize][b as usize] && n.abs_diff(level) > 1 {
                            s.skips += 1;
                        }
                    }
                }
                let ns: Vec<u8> = self.neighbours(i, r).collect();
                if is_lone(level, &ns) {
                    s.isolated += 1;
                }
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

/// The per-house inputs to the score.
pub struct WeatherField {
    age: f32,
    seed: u32,
    noise: Perlin,
    /// Floor surface of the ground storey: rising damp is measured from here.
    ground_y: i32,
}

impl WeatherField {
    pub fn new(level: Weathering, seed: u32, ground_y: i32) -> Self {
        WeatherField { age: level.age(), seed, noise: Perlin::new(seed), ground_y }
    }

    /// How high rising damp reaches at this column.
    fn damp_rows(&self, p: Point3D) -> f32 {
        let f = DAMP_FREQ;
        let n = self.noise.get([p.x as f64 * f + 101.0, 0.5, p.z as f64 * f - 53.0]) as f32;
        let t = (n * 1.4 + 0.5).clamp(0.0, 1.0);
        DAMP_ROWS_MIN + t * (DAMP_ROWS_MAX - DAMP_ROWS_MIN)
    }

    /// Whether rising damp shows at this column at all (0..1).
    fn damp_patch(&self, p: Point3D) -> f32 {
        let f = DAMP_PATCH_FREQ;
        let n = self.noise.get([p.x as f64 * f - 211.0, 7.5, p.z as f64 * f + 89.0]) as f32;
        smoothstep(DAMP_PATCH_LO, DAMP_PATCH_HI, n)
    }

    fn blob(&self, p: Point3D) -> f32 {
        let f = BLOB_FREQ;
        // Two octaves; the second only roughens the outline.
        let n = self.noise.get([p.x as f64 * f, p.y as f64 * f * 1.4, p.z as f64 * f])
            + 0.35 * self.noise.get([p.x as f64 * f * 2.3 + 17.0, p.y as f64 * f * 3.0, p.z as f64 * f * 2.3 - 9.0]);
        smoothstep(BLOB_LO, BLOB_HI, n as f32)
    }

    /// The level grid of one wall, `mask(idx, ry)` saying which cells take
    /// weathering at all.
    fn grid(&self, seg: &WallSegment, cells: &[Point2D], mask: impl Fn(usize, u32) -> bool) -> Grid {
        let rows = seg.infill_rows().max().map_or(0, |r| r as usize + 1);
        let len = cells.len();
        let mut levels = vec![vec![None; rows]; len];
        let mut accent = vec![vec![false; rows]; len];

        let windows: Vec<_> = seg.openings.iter().filter(|o| matches!(o.kind, OpeningKind::Window(_))).collect();

        for (idx, cell) in cells.iter().enumerate() {
            for ry in seg.infill_rows() {
                if is_inside_opening(&seg.openings, idx as u32, ry) || !mask(idx, ry) {
                    continue;
                }
                let y = seg.base_y + ry as i32;
                let p = Point3D::new(cell.x, y, cell.y);

                let h = (y - self.ground_y).max(0) as f32;
                let damp = self.damp_rows(p);
                let base = (1.0 - (h + 0.5) / damp).clamp(0.0, 1.0) * self.damp_patch(p);

                // Distance (Chebyshev, in cells) to the nearest wall end or
                // opening; 1 = touching.
                let mut d = (idx.min(len - 1 - idx) + 1) as f32;
                for o in &seg.openings {
                    let (x0, x1) = (o.offset as i64, (o.offset + o.width) as i64 - 1);
                    let (y0, y1) = (o.y_offset as i64, (o.y_offset + o.height) as i64 - 1);
                    let dx = (x0 - idx as i64).max(idx as i64 - x1).max(0);
                    let dy = (y0 - ry as i64).max(ry as i64 - y1).max(0);
                    d = d.min(dx.max(dy) as f32);
                }
                let edge = EDGE_WEIGHT * (1.0 - (d - 1.0) / EDGE_CELLS).clamp(0.0, 1.0);

                // Drip: rows under a window sill, fading over a length rolled
                // per window (2 or 3), narrowing to the middle on wide windows.
                let mut drip: f32 = 0.0;
                for o in &windows {
                    if ry >= o.y_offset || (idx as u32) < o.offset || idx as u32 >= o.offset + o.width {
                        continue;
                    }
                    let k = (o.y_offset - ry) as f32; // 1 = right under the sill
                    let anchor = cells[o.offset as usize];
                    let length = 2.0 + (hash01(self.seed, anchor.x, seg.base_y, anchor.y) * 2.0).floor();
                    if k > length {
                        continue;
                    }
                    let centre = o.offset as f32 + (o.width as f32 - 1.0) / 2.0;
                    if k > 1.0 && (idx as f32 - centre).abs() > 0.5 {
                        continue;
                    }
                    drip = drip.max(DRIP_WEIGHT * (1.0 - (k - 1.0) / length));
                }

                let blob = self.blob(p);
                let union = 1.0 - (1.0 - base) * (1.0 - edge) * (1.0 - drip) * (1.0 - blob);
                let jitter = (hash01(self.seed.wrapping_add(1), p.x, p.y, p.z) - 0.5) * 2.0 * JITTER;
                let score = self.age * union + jitter * self.age.min(1.0);

                let level = THRESHOLDS.iter().filter(|&&t| score >= t).count() as u8;
                levels[idx][ry as usize] = Some(level);
                accent[idx][ry as usize] = drip > 0.0 && drip >= base.max(edge).max(blob);
            }
        }
        let mut grid = Grid { levels, accent };
        grid.smooth();
        grid
    }
}

/// The ramp step for a level on a ramp of `len` steps: every level on a full
/// three-step ramp, only the top level reaching the weathered end of a
/// two-step one.
fn ramp_index(level: u8, len: usize) -> usize {
    level as usize * len.saturating_sub(1) / (LEVELS as usize - 1)
}

/// Repaint the infill of every wall with its weathering ramp. Only cells in
/// `infill_cells` (what the infill pass placed) are touched, minus `covered`: cells
/// placed over the infill since (frame, roof, veranda). Returns the pattern
/// counts.
pub async fn weather_walls(
    ctx: &mut BuildCtx<'_>,
    wall_segs: &WallSegments,
    ground_infill: &WallInfill,
    upper_infill: &WallInfill,
    level: Weathering,
    infill_cells: &HashSet<Point3D>,
    covered: &HashSet<Point3D>,
) -> WeatheringStats {
    let mut stats = WeatheringStats::default();
    if level == Weathering::None {
        return stats;
    }
    let editor: &Editor = &*ctx.editor;
    let data = ctx.data;
    let palette = ctx.palette;
    let Some(ground_y) = wall_segs.segments_on_floor(0).map(|s| s.base_y).min() else {
        return stats;
    };
    let field = WeatherField::new(level, ctx.rng.next_i64() as u32, ground_y);
    let mut ramps: HashMap<MaterialId, Vec<MaterialId>> = HashMap::default();
    let mut placer = Placer::new(&data.materials, &mut *ctx.rng);

    for seg in &wall_segs.segments {
        let cells = segment_cells(seg);
        let infill = if seg.floor == 0 { ground_infill } else { upper_infill };
        let roles = infill.cell_roles(seg, cells.len());
        let grid = field.grid(seg, &cells, |idx, ry| roles(idx, ry).is_some());
        stats.add(&grid.stats());

        for (idx, cell) in cells.iter().enumerate() {
            for ry in seg.infill_rows() {
                let Some(level) = grid.levels[idx][ry as usize] else { continue };
                let point = Point3D::new(cell.x, seg.base_y + ry as i32, cell.y);
                if level == 0 || !infill_cells.contains(&point) || covered.contains(&point) {
                    continue; // clean cells already hold the base material
                }
                let Some(base) = roles(idx, ry).and_then(|role| palette.get_material(role)) else { continue };
                let ramp = ramps.entry(base.clone()).or_insert_with(|| Material::ramp(base, &data.materials));
                let step = &ramp[ramp_index(level, ramp.len())];
                if step != base {
                    placer.place_block_forced(editor, point, step, BlockForm::Block, None, None).await;
                }
            }
        }
    }
    stats
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Cardinal;
    use crate::generator::buildings_v2::walls::{Opening, WindowStyle};

    fn wall(len: i32, openings: Vec<Opening>) -> (WallSegment, Vec<Point2D>) {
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
            openings,
        };
        let cells = (0..len).map(|x| Point2D::new(x, 0)).collect();
        (seg, cells)
    }

    fn window(offset: u32, width: u32) -> Opening {
        Opening { kind: OpeningKind::Window(WindowStyle::Wide), offset, width, height: 2, y_offset: 1 }
    }

    #[test]
    fn ramp_index_spreads_levels_over_any_ramp() {
        assert_eq!((0..3).map(|l| ramp_index(l, 3)).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!((0..3).map(|l| ramp_index(l, 2)).collect::<Vec<_>>(), [0, 0, 1]);
        assert_eq!((0..3).map(|l| ramp_index(l, 1)).collect::<Vec<_>>(), [0, 0, 0]);
    }

    #[test]
    fn none_leaves_walls_clean() {
        let (seg, cells) = wall(12, vec![window(4, 2)]);
        let field = WeatherField::new(Weathering::None, 7, 64);
        let s = field.grid(&seg, &cells, |_, _| true).stats();
        assert_eq!(s.levels[1] + s.levels[2], 0);
    }

    #[test]
    fn heavy_walls_have_no_skips_or_lone_cells() {
        let mut total = WeatheringStats::default();
        for seed in 0..200u32 {
            let (seg, cells) = wall(5 + (seed % 14) as i32, vec![window(2, 1 + seed % 2)]);
            for level in [Weathering::Light, Weathering::Heavy] {
                let field = WeatherField::new(level, seed, 64);
                let s = field.grid(&seg, &cells, |_, _| true).stats();
                assert_eq!(s.skips, 0, "seed {seed} {level:?}: {s:?}");
                assert_eq!(s.isolated, 0, "seed {seed} {level:?}: {s:?}");
                total.add(&s);
            }
        }
        // Clean stays the majority and the darkest level the smallest.
        let [a, b, c] = total.levels;
        assert!(a > b && b > c && c > 0, "{total:?}");
    }

    #[test]
    fn base_row_weathers_most() {
        let (seg, cells) = wall(16, vec![]);
        let field = WeatherField::new(Weathering::Heavy, 3, 64);
        let g = field.grid(&seg, &cells, |_, _| true);
        let mean = |r: usize| g.levels.iter().map(|col| col[r].unwrap() as f32).sum::<f32>() / 16.0;
        assert!(mean(0) > mean(3), "row 0 {} vs row 3 {}", mean(0), mean(3));
    }
}

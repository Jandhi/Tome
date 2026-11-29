//! Building conditions: how well kept a house is, from `new` to `ruin`
//! (design: docs/plans/building_conditions.md).
//!
//! The condition scales the house's weathering age ([`Condition::weathering_scale`])
//! and, once the house is built, damages it:
//! - **decrepit** ([`decrepit::damage`]): small cosmetic damage on a house that
//!   is still lived in (roof holes, broken panes, knocked-out wall blocks,
//!   cobwebs, vines). Room, floor and stair plans are left alone, so the
//!   building invariants and NPC anchors still hold;
//! - **ruin** ([`ruin::collapse`]): the house sliced from the top by a noise
//!   cut surface, its walls notched and breached, most furniture gone, rubble
//!   on the floors, and anything left unsupported removed. Weathering runs on
//!   what remains.
//!
//! Every choice draws from the house's own `condition` stream.

mod burnt;
mod decrepit;
mod overgrowth;
mod ruin;

use serde::{Deserialize, Serialize};

use crate::editor::Editor;
use crate::generator::materials::{Material, MaterialId};
use crate::geometry::{Cardinal, Point2D, Point3D, Rect2D};
use crate::minecraft::{Block, BlockForm, BlockID};
use crate::noise::RNG;
use crate::util::{HashMap, HashSet};

use super::floors::FloorPlan;
use super::footprint::Footprint;
use super::frame::Frame;
use super::rooms::RoomPlan;
use super::walls::{WallSegments, WeatheringScore};

pub use burnt::burn as burn_house;
pub use decrepit::damage as damage_decrepit;
pub use overgrowth::{cobwebs, open_floor_plants, vines, wall_foot_plants};
pub use ruin::{check_ruin, collapse as collapse_ruin, RuinCut};

/// How well kept a house is. `aged` (today's houses) when open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    /// Light weathering, no damage.
    New,
    /// The weathering level as set (heavy by default), no damage.
    #[default]
    Aged,
    /// Heavier weathering and small cosmetic damage; still lived in.
    Decrepit,
    /// Heaviest weathering and structural collapse; nobody lives there.
    Ruin,
    /// Gutted by fire: what burns is gone, the rest charred and sooted;
    /// nobody lives there and nothing has grown back yet.
    Burnt,
}

impl Condition {
    pub const ALL: [Condition; 5] = [Condition::New, Condition::Aged, Condition::Decrepit, Condition::Ruin, Condition::Burnt];

    /// Multiplier on the weathering level's age.
    pub fn weathering_scale(self) -> f32 {
        match self {
            Condition::New => 0.6,
            Condition::Aged => 1.0,
            Condition::Decrepit => 1.35,
            Condition::Ruin => 1.5,
            // Not weathered: charred and sooted by its own pass.
            Condition::Burnt => 0.0,
        }
    }

    /// Whether people live here (NPC anchors, exterior props).
    pub fn lived_in(self) -> bool {
        !matches!(self, Condition::Ruin | Condition::Burnt)
    }

    /// The snake_case word a spec writes.
    pub fn label(self) -> &'static str {
        match self {
            Condition::New => "new",
            Condition::Aged => "aged",
            Condition::Decrepit => "decrepit",
            Condition::Ruin => "ruin",
            Condition::Burnt => "burnt",
        }
    }
}

/// Odds and rates from `data/conditions.yaml`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionData {
    /// Erosion rate (`0..=1`) per material group (its folder under
    /// `data/materials/`).
    pub erosion: std::collections::BTreeMap<String, f32>,
    /// For blocks of no material.
    pub erosion_default: f32,
    /// How readily each material group burns (`0..=1`), for burnt houses.
    pub burn: std::collections::BTreeMap<String, f32>,
    /// For blocks of no material that aren't obviously cloth or stone.
    pub burn_default: f32,
}

impl ConditionData {
    /// How fast `id` erodes (`0..=1`): its material group's rate.
    pub fn erosion(&self, id: &BlockID, materials: &Materials<'_>) -> f32 {
        materials.of(id).and_then(|m| self.erosion.get(m.group()).copied()).unwrap_or(self.erosion_default)
    }
}

/// The materials, searchable by block (first material by id that holds it).
pub struct Materials<'a> {
    pub all: &'a HashMap<MaterialId, Material>,
    ids: Vec<&'a MaterialId>,
}

impl<'a> Materials<'a> {
    pub fn new(all: &'a HashMap<MaterialId, Material>) -> Self {
        let mut ids: Vec<&MaterialId> = all.keys().collect();
        ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        Materials { all, ids }
    }

    pub fn of(&self, id: &BlockID) -> Option<&'a Material> {
        self.ids.iter().map(|m| &self.all[*m]).find(|mat| mat.get_form(id).is_some())
    }
}

/// One step of wear on a block's shape: a full block becomes stairs (its
/// back towards `uphill` when given), stairs become a slab on the same half,
/// a slab goes. `None` = air. Blocks of no material, or whose material lacks
/// the next shape, keep theirs (`Some` of the same block).
pub fn decay_shape(block: &Block, materials: &Materials<'_>, uphill: Option<Cardinal>, rng: &mut RNG) -> Option<Block> {
    let Some(mat) = materials.of(&block.id) else { return Some(block.clone()) };
    let form = mat.get_form(&block.id)?;
    let state = |pairs: Vec<(&str, String)>| Some(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
    let (next, st) = match form {
        BlockForm::Block => {
            let facing = uphill.unwrap_or(*rng.choose(&[Cardinal::North, Cardinal::East, Cardinal::South, Cardinal::West]));
            (BlockForm::Stairs, state(vec![("facing", facing.to_string()), ("half", "bottom".into())]))
        }
        BlockForm::Stairs => {
            let half = block.state.as_ref().and_then(|s| s.get("half")).cloned().unwrap_or_else(|| "bottom".into());
            (BlockForm::Slab, state(vec![("type", half)]))
        }
        BlockForm::Slab => return None,
        _ => return Some(block.clone()),
    };
    match mat.get_block(&next, rng) {
        Some(id) if mat.has_form(&next) => Some(Block::new(id.clone(), st, None)),
        _ => Some(block.clone()),
    }
}

/// What the condition pass did to a house (all zero for new and aged).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct DamageStats {
    /// Decrepit: roof holes punched, and roof blocks they took.
    pub roof_holes: u32,
    pub roof_blocks: u32,
    pub panes_broken: u32,
    pub shutters: u32,
    /// Wall-fill blocks knocked out or rotted.
    pub wall_holes: u32,
    pub cobwebs: u32,
    pub vines: u32,
    /// Grass, ferns, dead bushes and moss carpet placed.
    pub plants: u32,
    /// Ruin: its severity (`0..=1`; 0 for other conditions).
    pub severity: f32,
    /// House blocks removed (cut, bites, notches, breaches, furniture, lights,
    /// doors and glass).
    pub removed: u32,
    /// Of those, removed because nothing held them up any more.
    pub unsupported: u32,
    pub rubble: u32,
    pub notches: u32,
    pub breaches: u32,
    /// Furniture pieces left standing.
    pub furniture_kept: u32,
    /// Blocks worn down a shape (block to stairs, stairs to slab).
    pub decayed: u32,
    /// Burnt: blocks walked along their `charred` chain, and ash patches.
    pub charred: u32,
    pub ash: u32,
}

/// Everything the condition passes read about a built house. Cells are
/// build-area local.
pub struct HouseParts<'a> {
    pub frame: &'a Frame,
    /// The walled footprint (inset for an engawa).
    pub footprint: &'a Footprint,
    pub walls: &'a WallSegments,
    pub floor_plan: &'a FloorPlan,
    pub room_plan: &'a RoomPlan,
    /// Cells placed by the roof stage (surface, fill, gable walls, chimney).
    pub roof_cells: &'a [Point3D],
    /// Cells placed by the wall infill (not the frame).
    pub wall_fill: &'a [Point3D],
    /// Cells placed by the timber frame (posts and beams).
    pub frame_cells: &'a [Point3D],
    /// Cells placed by furnishing (rooms and rooftop terraces).
    pub furniture_cells: &'a [Point3D],
    /// Every cell the house placed.
    pub house_cells: &'a [Point3D],
    pub plot_bounds: Rect2D,
}

impl HouseParts<'_> {
    /// Columns nothing may open up over: stairs (and the air above them),
    /// beds and ladders.
    pub fn keep_out_columns(&self, editor: &Editor) -> HashSet<Point2D> {
        let mut out: HashSet<Point2D> = HashSet::default();
        for sw in &self.floor_plan.stairwells {
            out.extend(sw.positions.iter().copied());
        }
        for set in [&self.floor_plan.stair_bottoms, &self.floor_plan.stair_tops, &self.floor_plan.stair_air_above] {
            out.extend(set.iter().map(|&(_, x, z)| Point2D::new(x, z)));
        }
        for &p in self.house_cells {
            if let Some(b) = editor.placed_block(p) {
                if b.id.is_bed() || b.id.as_str().contains("ladder") {
                    out.insert(Point2D::new(p.x, p.z));
                }
            }
        }
        out
    }

    /// Exterior wall columns (every segment's cells, on any floor).
    pub fn wall_columns(&self) -> HashSet<Point2D> {
        self.walls.segments.iter().flat_map(super::walls::segment_cells).collect()
    }
}

/// The block at `p` as this run has left it: placed this run, else the
/// terrain. Where the world has no chunk there (a synthetic flat world), the
/// ground column below the heightmap reads as its ground block.
pub(crate) fn block_at(editor: &Editor, p: Point3D) -> Option<crate::minecraft::BlockID> {
    editor.current_block_id(p).or_else(|| {
        let world = editor.world();
        let c = Point2D::new(p.x, p.z);
        (world.get_height_at(c)? > p.y).then(|| world.get_ground_block(c).map(|b| b.id.clone())).flatten()
    })
}

/// Whether nothing (this run or the terrain) stands at `p`.
pub(crate) fn is_air(editor: &Editor, p: Point3D) -> bool {
    block_at(editor, p).map_or(true, |id| id.is_air())
}

/// The weathering wetness of every scored cell.
pub(crate) fn wetness(scores: &[WeatheringScore]) -> HashMap<Point3D, f32> {
    scores.iter().map(|c| (c.pos, c.wet)).collect()
}

/// Small deterministic hash of a cell, in `0..1`.
pub(crate) fn hash01(seed: u32, x: i32, y: i32, z: i32) -> f32 {
    let mut h = seed ^ 0x2545_F491;
    for v in [x, y, z] {
        h ^= v as u32;
        h = h.wrapping_mul(0x85EB_CA6B);
        h ^= h >> 13;
        h = h.wrapping_mul(0xC2B2_AE35);
        h ^= h >> 16;
    }
    (h & 0xFFFF) as f32 / 65535.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions_read_as_words() {
        for c in Condition::ALL {
            let yaml = serde_yaml::to_string(&c).unwrap();
            assert_eq!(yaml.trim(), c.label());
            assert_eq!(serde_yaml::from_str::<Condition>(c.label()).unwrap(), c);
        }
        assert_eq!(Condition::default(), Condition::Aged);
        assert_eq!(Condition::Aged.weathering_scale(), 1.0);
    }
}

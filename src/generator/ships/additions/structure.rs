//! What the raised deck structures (stern gallery, forecastle, deckhouse) share: the deck
//! they are fitted to ([`DeckSpace`]), the blocks they are made of ([`Plan`]) and what they
//! leave behind for later additions to work around ([`Structure`]).
//!
//! A structure's module plans pure geometry in the local frame; [`build`] places it. No
//! structure knows about the others: each only sees which deck cells are already taken.

use std::collections::{BTreeMap, HashMap as StateMap};

use crate::generator::materials::{MaterialPlacer, Placer};
use crate::geometry::Point3D;
use crate::minecraft::{string_to_block, BlockForm};
use crate::noise::RNG;
use crate::util::{HashMap, HashSet};

use super::super::palette::ShipPart;
use super::super::{ShipCtx, ShipDir};
use super::{DeckAddition, DeckContext, DeckState};

/// A structure standing on the weather deck.
#[derive(Debug, Clone)]
pub struct Structure {
    pub kind: DeckAddition,
    /// Outside length (fore and aft), width (across) and height above the deck, in blocks.
    /// The height is that of the roof, without rails and lanterns.
    pub size: Point3D,
    /// Deck cells `(x, z)` nothing else may stand on.
    pub covered: HashSet<(i32, i32)>,
    /// Highest block over each `(x, z)`, overhangs included: sails and spars stay above it.
    pub tops: HashMap<(i32, i32), i32>,
    /// Deck cells kept free so the door and the way up can be reached.
    pub approach: Vec<(i32, i32)>,
    /// Lower half of the door.
    pub door: Point3D,
    /// Lower half of the door to a second storey, reached over the lower roof.
    pub upper_door: Option<Point3D>,
    /// Every block placed, by local cell.
    pub cells: Vec<Point3D>,
}

/// The weather deck as a structure sees it.
pub struct DeckSpace<'a> {
    /// Tip-to-tip keel length.
    pub length: i32,
    pub max_beam: i32,
    /// Main deck (waterline) and weather deck floors.
    pub main_y: i32,
    pub top_y: i32,
    /// Half-beam per station of the weather deck; the railing stands on its edge.
    pub outline: &'a [i32],
    /// Prow deck edge, `(x, half-beam inside the rim)`.
    pub prow: &'a [(i32, i32)],
    /// Mast stations, stern to bow.
    pub masts: Vec<i32>,
    /// This ship's roll (0 to 99) for what the structure looks like.
    pub style: i32,
    /// Whether a gallery gets a second storey where it has room.
    pub tall_gallery: bool,
    structures: &'a [Structure],
}

impl DeckSpace<'_> {
    /// Half-beam of the deck at `x`, 0 off its ends.
    pub fn half(&self, x: i32) -> i32 {
        usize::try_from(x).ok().and_then(|x| self.outline.get(x)).copied().unwrap_or(0)
    }

    /// Whether another structure needs the deck cell `(x, z)`.
    pub fn taken(&self, x: i32, z: i32) -> bool {
        is_taken(self.structures, x, z)
    }
}

/// Whether one of `structures` covers the deck cell `(x, z)` or needs it kept free.
pub fn is_taken(structures: &[Structure], x: i32, z: i32) -> bool {
    structures.iter().any(|s| s.covered.contains(&(x, z)) || s.approach.contains(&(x, z)))
}

/// Highest block of `structures` over stations `xs`, up to `half` cells off the centreline.
pub fn top_over(structures: &[Structure], xs: std::ops::RangeInclusive<i32>, half: i32) -> Option<i32> {
    structures
        .iter()
        .flat_map(|s| &s.tops)
        .filter(|(&(x, z), _)| xs.contains(&x) && z.abs() <= half)
        .map(|(_, &y)| y)
        .max()
}

/// One planned block.
#[derive(Debug, Clone)]
struct Piece {
    material: Wood,
    facing: Option<ShipDir>,
    state: &'static [(&'static str, &'static str)],
    /// Fill in only where nothing stands yet (supports built against the hull).
    behind: bool,
}

#[derive(Debug, Clone, Copy)]
enum Wood {
    /// A form of the material the ship builds `ShipPart` of.
    Part(ShipPart, BlockForm),
    /// A block no wood changes, by id.
    Fixed(&'static str),
}

/// The blocks of one structure, each local cell once (the last one set wins).
#[derive(Debug, Default)]
pub struct Plan {
    /// Keyed `(y, x, z)`, so it is placed from the bottom up.
    pieces: BTreeMap<(i32, i32, i32), Piece>,
}

impl Plan {
    fn set(&mut self, at: Point3D, material: Wood, facing: Option<ShipDir>, state: &'static [(&'static str, &'static str)]) {
        self.pieces.insert((at.y, at.x, at.z), Piece { material, facing, state, behind: false });
    }

    pub fn block(&mut self, at: Point3D, part: ShipPart) {
        self.set(at, Wood::Part(part, BlockForm::Block), None, &[]);
    }

    pub fn fence(&mut self, at: Point3D) {
        self.set(at, Wood::Part(ShipPart::Railing, BlockForm::Fence), None, &[]);
    }

    pub fn top_slab(&mut self, at: Point3D, part: ShipPart) {
        self.set(at, Wood::Part(part, BlockForm::Slab), None, &[("type", "top")]);
    }

    /// A stair whose tall side is toward `facing`; `upside_down` hangs the step below.
    pub fn stairs(&mut self, at: Point3D, part: ShipPart, facing: ShipDir, upside_down: bool) {
        let state: &[_] = if upside_down { &[("half", "top")] } else { &[("half", "bottom")] };
        self.set(at, Wood::Part(part, BlockForm::Stairs), Some(facing), state);
    }

    /// A two-high door you walk through toward `facing`.
    pub fn door(&mut self, at: Point3D, facing: ShipDir) {
        let door = Wood::Part(ShipPart::Trim, BlockForm::Door);
        self.set(at, door, Some(facing), &[("half", "lower")]);
        self.set(at + Point3D::new(0, 1, 0), door, Some(facing), &[("half", "upper")]);
    }

    pub fn fixed(&mut self, at: Point3D, id: &'static str) {
        self.set(at, Wood::Fixed(id), None, &[]);
    }

    /// A ladder on the wall behind it, climbed facing away from `facing`.
    pub fn ladder(&mut self, at: Point3D, facing: ShipDir) {
        self.set(at, Wood::Fixed("ladder"), Some(facing), &[]);
    }

    /// Only fill `at` where the hull leaves it open.
    pub fn behind(&mut self, at: Point3D) {
        if let Some(piece) = self.pieces.get_mut(&(at.y, at.x, at.z)) {
            piece.behind = true;
        }
    }

    pub fn slab(&mut self, at: Point3D, part: ShipPart) {
        self.set(at, Wood::Part(part, BlockForm::Slab), None, &[("type", "bottom")]);
    }

    /// Walls around the cells `inside` holds, one row per `h` from 1 to `rows`: panels below,
    /// then windows between trim posts on row 2 of each storey (3 rows, floor included), corners in `corner`. A row may be wider than
    /// the one under it: brackets carry what hangs over.
    pub fn walls(&mut self, area: &Area, y: i32, rows: i32, corner: ShipPart, inside: impl Fn(i32, i32, i32) -> bool) {
        for h in 1..=rows {
            for (x, z) in area.cells().filter(|&(x, z)| inside(h, x, z)) {
                let open = |dx: i32, dz: i32| !inside(h, x + dx, z + dz);
                let (ends, sides) = (open(-1, 0) || open(1, 0), open(0, -1) || open(0, 1));
                if !ends && !sides {
                    continue;
                }
                let at = Point3D::new(x, y + h, z);
                let window = h % 3 == 2 && !(ends && sides) && if ends { z % 2 == 0 } else { (x - area.aft) % 2 == 1 };
                if window {
                    self.fixed(at, "glass_pane");
                } else if ends && sides {
                    self.block(at, corner);
                } else if h % 3 == 2 {
                    self.block(at, ShipPart::Trim);
                } else {
                    self.block(at, ShipPart::Topside);
                }
                if h > 1 && !inside(h - 1, x, z) {
                    let under = Point3D::new(x, y + h - 1, z);
                    self.stairs(under, ShipPart::Topside, inboard(x, z, |x, z| inside(h, x, z)), true);
                }
            }
        }
    }

    /// Leave `at` open.
    pub fn gap(&mut self, at: Point3D) {
        self.pieces.remove(&(at.y, at.x, at.z));
    }

    /// Place every block, bottom up.
    pub async fn place(&self, ctx: &mut ShipCtx<'_>, dc: &DeckContext<'_>, mut rng: RNG) {
        for (&(y, x, z), piece) in &self.pieces {
            let at = dc.placement.to_world(Point3D::new(x, y, z));
            let mut block_state: StateMap<String, String> =
                piece.state.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            if let Some(dir) = piece.facing {
                block_state.insert("facing".into(), dc.placement.world_cardinal(dir).to_string());
            }
            match piece.material {
                Wood::Part(part, form) => {
                    let material = dc.ship_palette.material(ctx.palette, part);
                    let mut placer = MaterialPlacer::new(Placer::new(&ctx.data.materials, &mut rng), material);
                    if piece.behind {
                        placer.place_block(ctx.editor, at, form, Some(&block_state), None).await;
                    } else {
                        placer.place_block_forced(ctx.editor, at, form, Some(&block_state), None).await;
                    }
                }
                Wood::Fixed(id) => {
                    let mut block = string_to_block(&format!("minecraft:{id}")).expect("a plain block id parses");
                    if !block_state.is_empty() {
                        block.state = Some(block_state);
                    }
                    ctx.editor.place_block_forced(&block, at).await;
                }
            }
        }
    }

    /// Any wooden `form` of `part`.
    pub fn form(&mut self, at: Point3D, part: ShipPart, form: BlockForm, facing: Option<ShipDir>, state: &'static [(&'static str, &'static str)]) {
        self.set(at, Wood::Part(part, form), facing, state);
    }

    /// A trapdoor standing open against the block behind it, seen from `facing`.
    pub fn shutter(&mut self, at: Point3D, part: ShipPart, facing: ShipDir) {
        self.form(at, part, BlockForm::Trapdoor, Some(facing), &[("open", "true"), ("half", "bottom")]);
    }

    /// A block no wood changes, in a given state.
    pub fn fixed_state(&mut self, at: Point3D, id: &'static str, facing: Option<ShipDir>, state: &'static [(&'static str, &'static str)]) {
        self.set(at, Wood::Fixed(id), facing, state);
    }

    /// Every cell it sets, bottom up.
    pub fn cells(&self) -> impl Iterator<Item = Point3D> + '_ {
        self.pieces.keys().map(|&(y, x, z)| Point3D::new(x, y, z))
    }
}

/// A rectangle of deck cells, `half` cells to each side of the centreline.
#[derive(Debug, Clone, Copy)]
pub struct Area {
    pub aft: i32,
    pub fore: i32,
    pub half: i32,
}

impl Area {
    pub fn cells(self) -> impl Iterator<Item = (i32, i32)> {
        (self.aft..=self.fore).flat_map(move |x| (-self.half..=self.half).map(move |z| (x, z)))
    }
}

/// The way from the edge cell `(x, z)` into the area `inside` holds.
fn inboard(x: i32, z: i32, inside: impl Fn(i32, i32) -> bool) -> ShipDir {
    if z > 0 && !inside(x, z + 1) {
        ShipDir::Port
    } else if z < 0 && !inside(x, z - 1) {
        ShipDir::Starboard
    } else if !inside(x - 1, z) {
        ShipDir::Bow
    } else {
        ShipDir::Stern
    }
}

/// A planned structure: its blocks, its door and what it needs of the deck.
pub struct Planned {
    pub plan: Plan,
    pub size: Point3D,
    pub covered: HashSet<(i32, i32)>,
    pub approach: Vec<(i32, i32)>,
    pub door: Point3D,
    pub upper_door: Option<Point3D>,
}

/// Fit one structure to the deck with `plan` and place it. Does nothing where it does not fit.
pub async fn build(
    ctx: &mut ShipCtx<'_>,
    dc: &DeckContext<'_>,
    state: &mut DeckState,
    kind: DeckAddition,
    plan: impl Fn(&DeckSpace) -> Option<Planned>,
) {
    let space = DeckSpace {
        length: dc.hull.length,
        max_beam: dc.hull.max_beam,
        main_y: dc.deck.deck_y,
        top_y: state.top_y,
        outline: &state.top_outline,
        prow: state.bowsprit.as_ref().map_or(&[], |b| &b.deck_outline),
        masts: dc.mast_stations.clone(),
        style: ctx.rng.fork(&format!("{kind:?} style")).rand_i32(100),
        tall_gallery: dc.tall_gallery,
        structures: &state.structures,
    };
    let Some(planned) = plan(&space) else { return };
    let taken = |&(x, z): &(i32, i32)| space.taken(x, z);
    if planned.covered.iter().any(taken) || planned.approach.iter().any(taken) {
        return;
    }

    let rng = ctx.rng.fork(&format!("{kind:?} blocks"));
    planned.plan.place(ctx, dc, rng).await;

    let mut tops: HashMap<(i32, i32), i32> = HashMap::default();
    for c in planned.plan.cells().filter(|c| c.y > state.top_y) {
        let top = tops.entry((c.x, c.z)).or_insert(c.y);
        *top = (*top).max(c.y);
    }
    // Gun ports this structure closed stay closed (see `restamp_gun_ports`).
    let cells: HashSet<Point3D> = planned.plan.cells().collect();
    state.gun_ports.retain(|(c, dir)| {
        let out = if *dir == ShipDir::Starboard { 1 } else { -1 };
        !cells.contains(c) && !cells.contains(&Point3D::new(c.x, c.y, c.z + out))
    });
    state.structures.push(Structure {
        kind,
        size: planned.size,
        covered: planned.covered,
        tops,
        approach: planned.approach,
        door: planned.door,
        upper_door: planned.upper_door,
        cells: planned.plan.cells().collect(),
    });
}

#[cfg(test)]
mod tests;

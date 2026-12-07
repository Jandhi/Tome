//! House plots: how much ground a town house owns, graded by how far it stands
//! from the town centre.
//!
//! The urban area is split by distance from its centroid ([`RingMap`]): the
//! nearest 40% of its area is the core, the next 35% the middle ring, the rest
//! the outer ring. The core packs terraced rows on small lots; the further out,
//! the larger the lots, the wider the gap between neighbours and the deeper
//! the ground each house is given ([`Ring`]: 24/32/40-cell lots, 0/1/2-cell
//! gaps, 3/7/10 deep). Lots are graded per piece as blocks are cut
//! (`districts::subdivide::subdivide_block_graded`).
//!
//! Not every house owns a plot ([`has_plot`], [`Ring::plot_chance`]): 40% of
//! core terrace rows (rolled per row, so a street reads as one terrace), 85%
//! of middle-ring houses and every outer-ring house and manor. A house
//! without one holds no ground, gets no back door and no garden, so the next
//! row may build right up against its back wall.
//!
//! Settlement placement reserves a plot's ground behind the house outside the
//! core, and asks for a back door where there is ground behind
//! (`BuildingContext::back_door`; in the core only with two free cells behind
//! the back wall the door goes in, [`behind_back_wall`]).
//! After the houses are placed, [`plan_gardens`] hands every house the strip
//! of its lot behind it (plus its side gap), stepping over door ramps
//! ([`door_cells`]); outer-ring yards also take the lot's leftover ground, and
//! a one-cell strip of free ground between two gardens goes to the
//! lower-numbered one. Free ground that no street reaches once the gardens
//! are fenced off (a sliver or yard shut in between gardens, houses and the
//! town wall, [`dead_zones`]) is shared out to the gardens round it, so the
//! fences and walls go round it instead of sealing it. The settlement claims
//! each garden under the house's own building id (`World::new_building_id`);
//! what is left goes to the open-space pass, so the core and middle ring keep
//! their plazas and nooks.
//! `TOME_DEBUG_GARDENS=1` dumps the gardens and density data to `output/`.

use crate::util::{HashMap, HashSet};

use crate::editor::{Editor, World};
use crate::generator::buildings::BuildingID;
use crate::generator::buildings_v2::HouseOutput;
use crate::generator::BuildClaim;
use crate::geometry::{Cardinal, Point2D, Point3D, Rect2D, CARDINALS_2D};
use crate::noise::{Seed, RNG};

/// How far a block lies from the town centre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ring {
    Core,
    Middle,
    Outer,
}

impl Ring {
    /// Largest side of an interior lot before it is cut again by an alley.
    pub fn max_lot_dim(self) -> i32 {
        match self {
            Ring::Core => 24,
            Ring::Middle => 32,
            Ring::Outer => 40,
        }
    }

    /// Depth of the lot strip kept along a main road.
    pub fn ribbon_depth(self) -> i32 {
        match self {
            Ring::Core => 14,
            Ring::Middle => 18,
            Ring::Outer => 22,
        }
    }

    /// Cells left open between neighbouring houses on one frontage.
    pub fn side_gap(self) -> i32 {
        match self {
            Ring::Core => 0,
            Ring::Middle => 1,
            Ring::Outer => 2,
        }
    }

    /// Deepest back garden a house is given behind its back wall.
    pub fn garden_depth(self) -> i32 {
        match self {
            Ring::Core => 3,
            Ring::Middle => 7,
            Ring::Outer => 10,
        }
    }

    /// Percent chance a house here owns a plot. In the core it is rolled once
    /// per terrace row (see [`has_plot`]), so whole rows back onto their
    /// neighbours; elsewhere once per house.
    pub fn plot_chance(self) -> i32 {
        match self {
            Ring::Core => 40,
            Ring::Middle => 85,
            Ring::Outer => 100,
        }
    }
}

/// Whether the house at `cursor` on frontage `frontage` of tier `tier` of lot
/// `lot` owns a plot. Keyed off the town seed and the slot rather than drawn
/// from the town stream, so it changes no other choice. A house without one
/// holds no ground behind it, gets no back door and no garden: the next row
/// may build right up against it, as in the densest streets.
pub fn has_plot(seed: Seed, ring: Ring, lot: usize, tier: usize, frontage: usize, cursor: i32) -> bool {
    let key = match ring {
        Ring::Core => format!("plot:{lot}:{tier}:{frontage}"),
        _ => format!("plot:{lot}:{tier}:{frontage}:{cursor}"),
    };
    RNG::from_seed_and_string(seed, &key).percent(ring.plot_chance())
}

/// The first cell outside the footprint behind the middle of its longest
/// straight back wall (the wall whose outside faces `into`): where
/// `walls::place_back_door` puts a back door.
pub fn behind_back_wall(rects: &[Rect2D], into: Point2D) -> Option<Point2D> {
    let inside = |p: Point2D| rects.iter().any(|r| r.contains(p));
    // Back-edge cells, keyed by their depth along `into`, then by position
    // along the wall.
    let along = Point2D::new(into.y.abs(), into.x.abs());
    let depth = |p: Point2D| p.x * into.x + p.y * into.y;
    let pos = |p: Point2D| p.x * along.x + p.y * along.y;
    let mut edge: Vec<Point2D> = rects
        .iter()
        .flat_map(|r| {
            (r.min().x..r.min().x + r.size.x).flat_map(move |x| (r.min().y..r.min().y + r.size.y).map(move |z| Point2D::new(x, z)))
        })
        .filter(|&p| !inside(p + into))
        .collect();
    edge.sort_by_key(|&p| (depth(p), pos(p)));
    edge.dedup();
    let mut best: Option<(usize, Point2D)> = None;
    let mut i = 0;
    while i < edge.len() {
        let mut j = i + 1;
        while j < edge.len() && depth(edge[j]) == depth(edge[i]) && pos(edge[j]) == pos(edge[j - 1]) + 1 {
            j += 1;
        }
        let len = j - i;
        if best.map_or(true, |(l, _)| len > l) {
            best = Some((len, edge[i + len / 2]));
        }
        i = j;
    }
    best.map(|(_, mid)| mid + into)
}

/// Grades ground into [`Ring`]s by distance from the urban centroid: the
/// nearest 40% of the town's area is the core, the next 35% the middle ring,
/// the rest the outer ring. A set of cells is graded by its centroid.
pub struct RingMap {
    centre: Point2D,
    core: f32,
    middle: f32,
}

impl RingMap {
    pub fn new(urban: &HashSet<Point2D>) -> Self {
        let centre = centroid(urban);
        let mut d: Vec<f32> = urban.iter().map(|c| dist(*c, centre)).collect();
        d.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let at = |q: usize| d.get(d.len() * q / 100).copied().unwrap_or(0.0);
        Self { centre, core: at(40), middle: at(75) }
    }

    pub fn ring_of(&self, cells: &HashSet<Point2D>) -> Ring {
        let r = dist(centroid(cells), self.centre);
        if r < self.core {
            Ring::Core
        } else if r < self.middle {
            Ring::Middle
        } else {
            Ring::Outer
        }
    }
}

fn centroid(cells: &HashSet<Point2D>) -> Point2D {
    let n = cells.len().max(1) as i64;
    let (sx, sz) = cells.iter().fold((0i64, 0i64), |(ax, az), c| (ax + c.x as i64, az + c.y as i64));
    Point2D::new((sx / n) as i32, (sz / n) as i32)
}

fn dist(a: Point2D, b: Point2D) -> f32 {
    (((a.x - b.x) as f32).powi(2) + ((a.y - b.y) as f32).powi(2)).sqrt()
}

/// A town house as placed, enough to find the ground behind it.
#[derive(Debug, Clone)]
pub struct PlacedHouse {
    /// Frontage cells the house stands on, then its side-gap cells.
    pub front: Vec<Point2D>,
    /// How many of `front` the house itself covers (the rest is its side gap).
    pub width: usize,
    /// Depth of the house's core rect, away from the road.
    pub depth: i32,
    /// Side of the house that faces the road.
    pub outward: Cardinal,
    /// The id the house's cells are claimed under.
    pub building: BuildingID,
    pub ring: Ring,
    pub lot: usize,
    /// Whether the house owns a plot ([`has_plot`]); without one it gets no
    /// garden.
    pub has_plot: bool,
    /// Cells the house's door steps stand on (see [`door_cells`]): no garden
    /// takes them, so its soil never buries a step.
    pub ramp_cells: Vec<Point2D>,
    /// Where each ground-floor door lets out onto the ground: a garden path
    /// starts from the one that opens into the garden.
    pub entrances: Vec<Point2D>,
    /// The house is a ruin: its garden is gardened overgrown.
    pub overgrown: bool,
}

/// A built house's door cells: `(ramp_cells, entrances)`. Ramp cells are every
/// cell a door's landing, platform or steps stand on where the ground did not
/// meet the sill; entrances are where each door lets out at ground level.
pub fn door_cells(out: &HouseOutput) -> (Vec<Point2D>, Vec<Point2D>) {
    let mut ramp = Vec::new();
    for r in &out.door_ramps {
        let pair = Point2D::from(r.wide_dir);
        let mut add = |c: Point2D| {
            ramp.push(c);
            if r.width == 2 {
                ramp.push(c + pair);
            }
        };
        add(r.landing_cell);
        if let Some(p) = &r.platform_extension {
            add(p.cell);
        }
        for s in &r.steps {
            add(s.cell);
        }
    }
    (ramp, out.door_entrances.clone())
}

/// One house's garden: the cells it owns behind and beside the house.
#[derive(Debug, Clone)]
pub struct Garden {
    pub house: usize,
    pub building: BuildingID,
    pub ring: Ring,
    pub cells: Vec<Point2D>,
    /// Unit step away from the road, into the lot.
    pub into: Point2D,
    /// Side-gap cells that touch the road: where the garden gate goes.
    pub gates: Vec<Point2D>,
    /// The house's door entrances (see [`PlacedHouse::entrances`]).
    pub doors: Vec<Point2D>,
}

/// Smallest garden worth keeping; smaller scraps stay unclaimed.
const MIN_GARDEN: usize = 3;

/// Give each house the free cells of its lot behind it, column by column from
/// its frontage, up to its ring's garden depth. Where another house stands at
/// the far end of a column, the run is split so each gets its half.
pub fn plan_gardens(world: &World, houses: &[PlacedHouse], lots: &[HashSet<Point2D>]) -> Vec<Garden> {
    let steps: HashSet<Point2D> = houses.iter().flat_map(|h| h.ramp_cells.iter().copied()).collect();
    let free = |c: Point2D| !steps.contains(&c) && matches!(world.get_claim(c), Some(BuildClaim::None | BuildClaim::Nature));
    let mut taken: HashSet<Point2D> = HashSet::default();
    let mut gardens = Vec::new();
    for (hi, h) in houses.iter().enumerate() {
        if !h.has_plot {
            continue;
        }
        let lot = &lots[h.lot];
        let road = Point2D::from(h.outward);
        let into = Point2D::new(-road.x, -road.y);
        let own = |c: Point2D| world.get_claim(c) == Some(BuildClaim::Building(h.building));
        let cap = h.ring.garden_depth();
        let mut cells: Vec<Point2D> = Vec::new();
        let mut gates: Vec<Point2D> = Vec::new();
        for (i, &f) in h.front.iter().enumerate() {
            let gap_column = i >= h.width;
            let mut beside: Vec<Point2D> = Vec::new();
            let mut behind: Vec<Point2D> = Vec::new();
            let mut hit_building = false;
            // A house column first crosses any verge in front of the house
            // (diagonal roads seat houses back from the frontage), then the
            // house; only what lies past it is garden.
            let mut met_house = gap_column;
            let mut s = 0;
            loop {
                let c = f + into * s;
                s += 1;
                if !lot.contains(&c) || taken.contains(&c) {
                    break;
                }
                if own(c) {
                    met_house = true;
                    continue;
                }
                if steps.contains(&c) {
                    // Door steps behind the house: step over them.
                    continue;
                }
                if !met_house {
                    if s > 16 {
                        break;
                    }
                    continue;
                }
                if !free(c) {
                    hit_building = matches!(world.get_claim(c), Some(BuildClaim::Building(_)));
                    break;
                }
                if gap_column && s - 1 < h.depth {
                    // Level with the house: the side gap.
                    beside.push(c);
                } else {
                    behind.push(c);
                }
            }
            // Facing a house across the lot, split the gap with it; the outer
            // ring takes its whole half, so no strip is left between yards.
            let keep = match (hit_building, h.ring) {
                (true, Ring::Outer) => (behind.len() / 2).min(2 * cap as usize),
                (true, _) => (behind.len() / 2).min(cap as usize),
                (false, _) => behind.len().min(cap as usize),
            };
            behind.truncate(keep);
            if gap_column && beside.first() == Some(&f) {
                gates.push(f);
            }
            cells.extend(beside);
            cells.extend(behind);
        }
        if cells.len() < MIN_GARDEN {
            continue;
        }
        taken.extend(cells.iter().copied());
        gardens.push(Garden { house: hi, building: h.building, ring: h.ring, cells, into, gates, doors: h.entrances.clone() });
    }

    // In the outer ring, yards grow into the lot's leftover ground (a
    // breadth-first flood from every yard at once, so each takes what is
    // nearest): out there the open middle of a lot is yards, not a plaza.
    // Nearer the centre what is left stays for squares and nooks.
    let mut queue: std::collections::VecDeque<(Point2D, usize, i32)> = Default::default();
    for (gi, g) in gardens.iter().enumerate() {
        if g.ring != Ring::Outer {
            continue;
        }
        for &c in &g.cells {
            queue.push_back((c, gi, 0));
        }
    }
    let mut grown: Vec<Vec<Point2D>> = vec![Vec::new(); gardens.len()];
    while let Some((c, gi, d)) = queue.pop_front() {
        let g = &gardens[gi];
        if d >= g.ring.garden_depth() {
            continue;
        }
        let lot = &lots[houses[g.house].lot];
        for dir in CARDINALS_2D {
            let n = c + dir;
            if taken.contains(&n) || !lot.contains(&n) || !free(n) {
                continue;
            }
            taken.insert(n);
            grown[gi].push(n);
            queue.push_back((n, gi, d + 1));
        }
    }
    for (g, extra) in gardens.iter_mut().zip(grown) {
        g.cells.extend(extra);
    }

    // A one-cell strip of free ground left between two gardens (or a notch
    // in one) goes to the lower-numbered of them: otherwise each fences its
    // own side and two fence lines run a block apart.
    let mut owner: HashMap<Point2D, usize> = HashMap::default();
    for (gi, g) in gardens.iter().enumerate() {
        for &c in &g.cells {
            owner.insert(c, gi);
        }
    }
    let mut strip: Vec<Point2D> = gardens
        .iter()
        .flat_map(|g| g.cells.iter().flat_map(|&c| CARDINALS_2D.iter().map(move |d| c + *d)))
        .filter(|n| !owner.contains_key(n) && !taken.contains(n) && free(*n))
        .collect();
    strip.sort_by_key(|c| (c.x, c.y));
    strip.dedup();
    let mut extra: Vec<(Point2D, usize)> = Vec::new();
    for c in strip {
        let across = [Point2D::new(1, 0), Point2D::new(0, 1)].iter().find_map(|&d| {
            match (owner.get(&(c + d)), owner.get(&(c - d))) {
                (Some(&a), Some(&b)) => Some(a.min(b)),
                _ => None,
            }
        });
        if let Some(gi) = across {
            extra.push((c, gi));
        }
    }
    for (c, gi) in extra {
        gardens[gi].cells.push(c);
    }
    let blocked = |c: Point2D| steps.contains(&c) || !free(c);
    let reaches_street = |c: Point2D| {
        matches!(world.get_claim(c), None | Some(BuildClaim::Path(_) | BuildClaim::PathPlanned(_) | BuildClaim::Gate))
    };
    let pockets = dead_zones(&gardens, &blocked, &reaches_street);
    if !pockets.is_empty() {
        log::info!(
            "Gardens: {} pockets of ground no street reaches ({} cells) shared out to the gardens round them",
            pockets.len(),
            pockets.iter().map(Vec::len).sum::<usize>(),
        );
    }
    absorb_pockets(&mut gardens, &pockets);
    gardens
}

/// Hand each pocket's cells to the gardens round it, each cell to the
/// nearest (a breadth-first flood from all of them at once).
fn absorb_pockets(gardens: &mut [Garden], pockets: &[Vec<Point2D>]) {
    let owners = garden_owners(gardens);
    let mut grown: Vec<Vec<Point2D>> = vec![Vec::new(); gardens.len()];
    for pocket in pockets {
        let mut left: HashSet<Point2D> = pocket.iter().copied().collect();
        let mut queue: std::collections::VecDeque<(Point2D, usize)> = Default::default();
        for &c in pocket {
            for d in CARDINALS_2D {
                if let Some(&gi) = owners.get(&(c + d)) {
                    queue.push_back((c + d, gi));
                }
            }
        }
        while let Some((c, gi)) = queue.pop_front() {
            for d in CARDINALS_2D {
                let n = c + d;
                if left.remove(&n) {
                    grown[gi].push(n);
                    queue.push_back((n, gi));
                }
            }
        }
    }
    for (g, extra) in gardens.iter_mut().zip(grown) {
        g.cells.extend(extra);
    }
}

/// Most cells a dead-zone search floods before calling the ground open.
const DEAD_ZONE_SEARCH: usize = 4000;

/// Free ground beside the gardens that no street reaches once every garden
/// cell is shut off (a fence or wall may stand on any of them): each pocket's
/// cells, sorted. `blocked` is ground no one walks over (buildings, other
/// claims), `reaches_street` a cell that is a street, a gate or past the
/// build area. A flood bigger than `DEAD_ZONE_SEARCH` counts as open.
fn dead_zones(
    gardens: &[Garden],
    blocked: &dyn Fn(Point2D) -> bool,
    reaches_street: &dyn Fn(Point2D) -> bool,
) -> Vec<Vec<Point2D>> {
    let garden: HashSet<Point2D> = gardens.iter().flat_map(|g| g.cells.iter().copied()).collect();
    let mut seeds: Vec<Point2D> = garden
        .iter()
        .flat_map(|&c| CARDINALS_2D.iter().map(move |d| c + *d))
        .filter(|n| !garden.contains(n) && !blocked(*n))
        .collect();
    seeds.sort_by_key(|c| (c.x, c.y));
    seeds.dedup();
    // Cells already settled: in a dead pocket, or flooded from one that
    // reached a street (a flood stops early, so only part of its ground).
    let mut dead: HashSet<Point2D> = HashSet::default();
    let mut open_ground: HashSet<Point2D> = HashSet::default();
    let mut pockets = Vec::new();
    for s in seeds {
        if dead.contains(&s) || open_ground.contains(&s) {
            continue;
        }
        let mut pocket = vec![s];
        let mut here: HashSet<Point2D> = HashSet::from_iter([s]);
        let mut open = false;
        let mut i = 0;
        while i < pocket.len() && !open {
            let c = pocket[i];
            i += 1;
            for d in CARDINALS_2D {
                let n = c + d;
                if garden.contains(&n) || here.contains(&n) {
                    continue;
                }
                if reaches_street(n) || open_ground.contains(&n) {
                    open = true;
                }
                if blocked(n) {
                    continue;
                }
                here.insert(n);
                pocket.push(n);
            }
            open |= pocket.len() > DEAD_ZONE_SEARCH;
        }
        if open {
            open_ground.extend(pocket);
        } else {
            dead.extend(pocket.iter().copied());
            pocket.sort_by_key(|c| (c.x, c.y));
            pockets.push(pocket);
        }
    }
    pockets
}

/// Cell -> index into `gardens`, for telling neighbouring gardens apart.
pub fn garden_owners(gardens: &[Garden]) -> HashMap<Point2D, usize> {
    let mut m = HashMap::default();
    for (i, g) in gardens.iter().enumerate() {
        for &c in &g.cells {
            m.insert(c, i);
        }
    }
    m
}

/// Gardens smaller than this get no fence.
pub const FENCE_MIN_AREA: usize = 8;
/// A fenced garden keeps at least this many cells inside its fence...
const FENCE_MIN_INSIDE: usize = 6;
/// ...spread over at least this many rows back from its house.
const FENCE_MIN_DEPTH: usize = 2;

/// Every garden's fence posts, planned together so they join up. Only gardens
/// with room left inside a fence get one (slivers stay open). A garden fences
/// each of its cells on an edge that isn't its own house wall or the town
/// wall (which is boundary enough; a town gate is not); where two
/// fenced gardens meet there is one line: the lower-numbered one fences,
/// unless the other's cell there is already a post. Fences join only north,
/// south, east and west, so a diagonal step (within a garden or where two
/// gardens' lines meet) gets a post on a garden cell between. Then posts in
/// front of a door (any of `houses`' steps or entrances, or any placed door
/// block beside the cell), corners of 2x2 squares and posts boxing in a pocket
/// of one or two cells are removed, and any post left standing alone, or
/// sticking out one block from a line, is dropped.
pub fn plan_fences(editor: &Editor, gardens: &[Garden], owners: &HashMap<Point2D, usize>, houses: &[PlacedHouse]) -> HashSet<Point2D> {
    let world = editor.world();
    let own_wall = |gi: usize, c: Point2D| {
        !owners.contains_key(&c) && world.get_claim(c) == Some(BuildClaim::Building(gardens[gi].building))
    };
    let inside = |gi: usize, c: Point2D| owners.get(&c) == Some(&gi) || own_wall(gi, c);
    // Town wall standing beside a garden. The claim alone won't do: it also
    // covers walkways and towers that overhang open ground, so a block must
    // have been placed at head height, seen from the garden.
    let town_walls: HashSet<Point2D> = owners
        .keys()
        .filter_map(|&c| Some((c, world.get_ocean_floor_height_at(c)?)))
        .flat_map(|(c, h)| CARDINALS_2D.iter().map(move |d| (c + *d, h)))
        .filter(|(n, h)| {
            world.get_claim(*n) == Some(BuildClaim::Wall)
                && editor.get_cached_block(Point3D::new(n.x, h + 1, n.y)).is_some_and(|b| !b.id.is_air())
        })
        .map(|(n, _)| n)
        .collect();
    // Which gardens get a fence: enough cells that no fence could stand on
    // (every neighbour its own), over at least two rows.
    let eligible: Vec<bool> = gardens
        .iter()
        .enumerate()
        .map(|(gi, g)| {
            if g.cells.len() < FENCE_MIN_AREA {
                return false;
            }
            let core: Vec<Point2D> =
                g.cells.iter().copied().filter(|&c| CARDINALS_2D.iter().all(|d| inside(gi, c + *d) || town_walls.contains(&(c + *d)))).collect();
            let rows: HashSet<i32> = core.iter().map(|c| c.x * g.into.x + c.y * g.into.y).collect();
            core.len() >= FENCE_MIN_INSIDE && rows.len() >= FENCE_MIN_DEPTH
        })
        .collect();
    let fenced_garden = |c: &Point2D| owners.get(c).is_some_and(|&g| eligible[g]);
    let mut fences: HashSet<Point2D> = HashSet::default();
    // Edges onto open ground (or an unfenced garden) first, then edges between
    // fenced gardens, highest-numbered garden first: by the time a garden
    // fences a shared edge, the far side's posts are final, so it can skip
    // the cells already fenced from there.
    let open = |c: Point2D| match owners.get(&c) {
        Some(&o) => !eligible[o],
        None => {
            !town_walls.contains(&c)
                && !matches!(world.get_claim(c), Some(BuildClaim::Building(_) | BuildClaim::Structure(_)))
        }
    };
    // Against an unfenced garden the line goes on that garden's edge cell,
    // so a sliver between two fenced gardens becomes their one shared line.
    for (gi, g) in gardens.iter().enumerate().filter(|(gi, _)| eligible[*gi]) {
        for &c in &g.cells {
            for d in CARDINALS_2D {
                let n = c + d;
                if inside(gi, n) || !open(n) {
                    continue;
                }
                fences.insert(if owners.contains_key(&n) { n } else { c });
            }
        }
    }
    for (gi, g) in gardens.iter().enumerate().rev().filter(|(gi, _)| eligible[*gi]) {
        for &c in &g.cells {
            let shared = CARDINALS_2D.iter().any(|d| {
                let n = c + *d;
                owners.get(&n).is_some_and(|&o| o != gi && eligible[o] && gi < o) && !fences.contains(&n)
            });
            if shared {
                fences.insert(c);
            }
        }
    }
    // A wall a fence can end against: a building, a structure or the town
    // wall, not a garden.
    let wall = |c: Point2D| {
        !owners.contains_key(&c)
            && (town_walls.contains(&c)
                || matches!(world.get_claim(c), Some(BuildClaim::Building(_) | BuildClaim::Structure(_))))
    };
    let fenced = fenced_garden;
    // Close diagonal steps.
    let mut sorted: Vec<Point2D> = fences.iter().copied().collect();
    sorted.sort_by_key(|c| (c.x, c.y));
    for c in sorted {
        for (dx, dz) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
            if !fences.contains(&(c + Point2D::new(dx, dz))) {
                continue;
            }
            let (a, b) = (c + Point2D::new(dx, 0), c + Point2D::new(0, dz));
            if fences.contains(&a) || fences.contains(&b) || wall(a) || wall(b) {
                continue;
            }
            if let Some(p) = [a, b].into_iter().find(|p| fenced(p)) {
                fences.insert(p);
            }
        }
    }
    // A line that stops just short of a wall or another fence, across another
    // garden's cells that aren't fenced there, carries on to meet it; one that
    // ends beside a house corner diagonally ahead steps sideways onto it.
    let mut sorted: Vec<Point2D> = fences.iter().copied().collect();
    sorted.sort_by_key(|c| (c.x, c.y));
    for c in sorted {
        let joined: Vec<Point2D> = CARDINALS_2D.iter().copied().filter(|d| fences.contains(&(c + *d)) || wall(c + *d)).collect();
        if joined.len() != 1 {
            continue;
        }
        let ahead = Point2D::new(-joined[0].x, -joined[0].y);
        // A house corner diagonally ahead: one post beside the end joins it.
        let side = [Point2D::new(ahead.y, ahead.x), Point2D::new(-ahead.y, -ahead.x)]
            .into_iter()
            .find(|s| wall(c + ahead + *s) && fenced(&(c + *s)) && !fences.contains(&(c + *s)));
        if let Some(s) = side {
            fences.insert(c + s);
            continue;
        }
        // The town wall starting diagonally ahead (the fence ran past a gate
        // or a gap in it): one more post stands against it.
        let across = Point2D::new(ahead.y, ahead.x);
        if fenced(&(c + ahead)) && [across, -across].iter().any(|s| town_walls.contains(&(c + ahead + *s))) {
            fences.insert(c + ahead);
            continue;
        }
        let mut run: Vec<Point2D> = Vec::new();
        let mut p = c + ahead;
        for _ in 0..3 {
            if fences.contains(&p) || wall(p) {
                fences.extend(run.iter().copied());
                break;
            }
            if !fenced(&p) {
                break;
            }
            run.push(p);
            p = p + ahead;
        }
    }
    let links = |f: &HashSet<Point2D>, c: Point2D| {
        CARDINALS_2D.iter().filter(|d| f.contains(&(c + **d)) || wall(c + **d)).count()
    };
    // Keep doors clear: no post on a door's steps or entrance, or beside any
    // placed door block (towers and structures too).
    let steps: HashSet<Point2D> = houses.iter().flat_map(|h| h.ramp_cells.iter().chain(&h.entrances).copied()).collect();
    let by_door = |c: Point2D| {
        steps.contains(&c)
            || world.get_ocean_floor_height_at(c).is_some_and(|h| {
                CARDINALS_2D.iter().any(|d| {
                    let n = c + *d;
                    (h - 2..=h + 3).any(|y| {
                        editor.get_cached_block(Point3D::new(n.x, y, n.y)).is_some_and(|b| {
                            let id = b.id.as_str();
                            id.ends_with("_door") && !id.ends_with("trapdoor")
                        })
                    })
                })
            })
    };
    let mut sorted: Vec<Point2D> = fences.iter().copied().collect();
    sorted.sort_by_key(|c| (c.x, c.y));
    for c in sorted {
        if by_door(c) {
            fences.remove(&c);
        }
    }
    // No two lines one cell apart: a strip of garden one cell wide between
    // posts (or a wall), two or more cells long, becomes a single line down
    // its middle; side posts that only ran along it go. Not along the town
    // wall: that would put the fence right up against it.
    let blocked = |f: &HashSet<Point2D>, c: Point2D| f.contains(&c) || wall(c);
    let neck = |f: &HashSet<Point2D>, c: Point2D, a: Point2D| {
        !blocked(f, c)
            && fenced(&c)
            && [c + a, c - a].iter().all(|s| blocked(f, *s) && !town_walls.contains(s))
    };
    // Converting a strip can leave another beside it: repeat a few times.
    for _ in 0..3 {
        let mut necks: Vec<(Point2D, Point2D)> = Vec::new();
        for (&c, _) in owners.iter() {
            for a in [Point2D::new(1, 0), Point2D::new(0, 1)] {
                let along = Point2D::new(a.y, a.x);
                if neck(&fences, c, a) && (neck(&fences, c + along, a) || neck(&fences, c - along, a)) && !by_door(c) {
                    necks.push((c, a));
                }
            }
        }
        necks.sort_by_key(|(c, a)| (c.x, c.y, a.x));
        if necks.is_empty() {
            break;
        }
        let before = fences.clone();
        for &(c, a) in &necks {
            fences.insert(c);
            for side in [c + a, c - a] {
                if before.contains(&side) && !blocked(&before, side + (side - c)) {
                    fences.remove(&side);
                }
            }
        }
    }
    // No 2x2 squares of posts: drop the corner with the fewest links outside
    // the square, then the one leaving the fewest new line ends.
    let mut sorted: Vec<Point2D> = fences.iter().copied().collect();
    sorted.sort_by_key(|c| (c.x, c.y));
    for c in sorted {
        let square = [c, c + Point2D::new(1, 0), c + Point2D::new(0, 1), c + Point2D::new(1, 1)];
        if !square.iter().all(|p| fences.contains(p)) {
            continue;
        }
        let cost = |p: Point2D| {
            let new_ends = CARDINALS_2D.iter().filter(|d| fences.contains(&(p + **d)) && links(&fences, p + **d) <= 2).count();
            (links(&fences, p) - 2) * 10 + new_ends
        };
        if let Some(&p) = square.iter().min_by_key(|p| cost(**p)) {
            fences.remove(&p);
        }
    }
    // No post boxed in on all four sides (a plain crossing of two lines
    // stays), and no pocket of one or two cells shut in by posts and walls:
    // open each through the post with the fewest links.
    for _ in 0..8 {
        let mut sorted: Vec<Point2D> = fences.iter().copied().collect();
        sorted.sort_by_key(|c| (c.x, c.y));
        let mut changed = false;
        for &c in &sorted {
            if !fences.contains(&c) || links(&fences, c) < 4 {
                continue;
            }
            let cross = CARDINALS_2D.iter().all(|d| fences.contains(&(c + *d)))
                && [(1, 1), (1, -1), (-1, 1), (-1, -1)].iter().all(|&(dx, dz)| !blocked(&fences, c + Point2D::new(dx, dz)));
            if !cross {
                fences.remove(&c);
                changed = true;
            }
        }
        for &c in &sorted {
            if !fences.contains(&c) {
                continue;
            }
            for d in CARDINALS_2D {
                let start = c + d;
                if blocked(&fences, start) {
                    continue;
                }
                let mut pocket = vec![start];
                let mut i = 0;
                while i < pocket.len() && pocket.len() <= 2 {
                    for e in CARDINALS_2D {
                        let n = pocket[i] + e;
                        if !blocked(&fences, n) && !pocket.contains(&n) {
                            pocket.push(n);
                        }
                    }
                    i += 1;
                }
                if pocket.len() > 2 {
                    continue;
                }
                // Posts beside the pocket that open onto ground outside it.
                let mut doors: Vec<Point2D> = pocket
                    .iter()
                    .flat_map(|&p| CARDINALS_2D.iter().map(move |e| p + *e))
                    .filter(|p| fences.contains(p))
                    .filter(|p| CARDINALS_2D.iter().any(|e| !blocked(&fences, *p + *e) && !pocket.contains(&(*p + *e))))
                    .collect();
                doors.sort_by_key(|p| (links(&fences, *p), p.x, p.y));
                if let Some(&p) = doors.first() {
                    fences.remove(&p);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    // Drop lone posts and one-block spurs off a line (a line's own end, where
    // its only neighbour carries on, stays).
    for _ in 0..2 {
        let mut drop: Vec<Point2D> = Vec::new();
        for &c in &fences {
            match links(&fences, c) {
                0 => drop.push(c),
                1 => {
                    let n = CARDINALS_2D.iter().map(|d| c + *d).find(|n| fences.contains(n));
                    if n.is_some_and(|n| links(&fences, n) >= 3) {
                        drop.push(c);
                    }
                }
                _ => {}
            }
        }
        if drop.is_empty() {
            break;
        }
        for c in drop {
            fences.remove(&c);
        }
    }
    fences
}

/// The fence cells built as wall rather than fence: every walled garden's own
/// line, and any other garden's fence cell beside a walled garden's cell (the
/// shared line between them), so a wall and a fence never run side by side
/// or meet on one line; the wall wins. `walled[i]` says whether garden `i` is
/// walled.
///
/// Walls are full blocks, and two touching only at a corner already shut a
/// gap, so a wall's diagonal staircases are thinned (`thin_wall_steps`): the
/// cells dropped leave `fences` too and join the garden inside.
pub fn plan_walls(gardens: &[Garden], owners: &HashMap<Point2D, usize>, fences: &mut HashSet<Point2D>, walled: &[bool]) -> HashSet<Point2D> {
    let mut walls = wall_cells(gardens, owners, fences, walled);
    for c in thin_wall_steps(owners, &walls, fences) {
        walls.remove(&c);
        fences.remove(&c);
    }
    walls
}

/// Fit the fences (not the `walls`) to the ground outside them: a step of two
/// or more, up or down, is boundary enough, so its posts leave `fences`; where
/// the ground outside is one higher the post would stand in a dip, so it is
/// returned, to be raised a block and stand level with that ground. Between
/// two gardens the other garden is the outside, so a shared line stands level
/// with the higher one.
pub fn fit_fences_to_slopes(
    world: &World,
    owners: &HashMap<Point2D, usize>,
    fences: &mut HashSet<Point2D>,
    walls: &HashSet<Point2D>,
) -> HashSet<Point2D> {
    let solid = |c: Point2D| {
        !owners.contains_key(&c)
            && matches!(world.get_claim(c), Some(BuildClaim::Building(_) | BuildClaim::Structure(_) | BuildClaim::Wall))
    };
    fit_to_slopes(owners, fences, walls, &|c| world.get_ocean_floor_height_at(c), &solid)
}

/// Shortest stretch of posts dropped or raised together: posts at different
/// heights don't join, so following every bump would leave a line in pieces.
const SLOPE_MIN_RUN: usize = 3;

/// [`fit_fences_to_slopes`] over any ground: `solid` is a cell nobody stands
/// on (a building, the town wall), so not ground outside.
fn fit_to_slopes(
    owners: &HashMap<Point2D, usize>,
    fences: &mut HashSet<Point2D>,
    walls: &HashSet<Point2D>,
    height: &dyn Fn(Point2D) -> Option<i32>,
    solid: &dyn Fn(Point2D) -> bool,
) -> HashSet<Point2D> {
    let mut posts: Vec<Point2D> = fences.iter().copied().filter(|c| !walls.contains(c)).collect();
    posts.sort_by_key(|c| (c.x, c.y));
    // Steps from a post's ground to the ground outside it, beside the post or
    // (in the crook of a corner, where nothing beside it is outside) diagonal.
    let steps = |c: Point2D| -> Vec<i32> {
        let Some(h) = height(c) else { return Vec::new() };
        let step = |n: Point2D| {
            let outside = !fences.contains(&n) && owners.get(&n) != owners.get(&c) && !solid(n);
            outside.then(|| height(n).map(|m| m - h)).flatten()
        };
        let beside: Vec<i32> = CARDINALS_2D.iter().filter_map(|d| step(c + *d)).collect();
        if !beside.is_empty() {
            return beside;
        }
        [(1, 1), (1, -1), (-1, 1), (-1, -1)].iter().filter_map(|&(dx, dz)| step(c + Point2D::new(dx, dz))).collect()
    };
    let mut sheer: HashSet<Point2D> = HashSet::default();
    let mut dips: HashSet<Point2D> = HashSet::default();
    for &c in &posts {
        let s = steps(c);
        if s.is_empty() {
            continue;
        }
        if s.iter().all(|d| d.abs() >= 2) {
            sheer.insert(c);
        } else if s.contains(&1) {
            dips.insert(c);
        }
    }
    for c in long_runs(&sheer, SLOPE_MIN_RUN) {
        fences.remove(&c);
    }
    // A post left alone between two dropped stretches goes with them.
    for &c in &posts {
        if CARDINALS_2D.iter().all(|d| !fences.contains(&(c + *d)) && !solid(c + *d)) {
            fences.remove(&c);
        }
    }
    long_runs(&dips, SLOPE_MIN_RUN).into_iter().filter(|c| fences.contains(c)).collect()
}

/// The cells of `cells` in connected runs of at least `min`.
fn long_runs(cells: &HashSet<Point2D>, min: usize) -> Vec<Point2D> {
    let mut seen: HashSet<Point2D> = HashSet::default();
    let mut out = Vec::new();
    for &s in cells {
        if !seen.insert(s) {
            continue;
        }
        let mut run = vec![s];
        let mut i = 0;
        while i < run.len() {
            for d in CARDINALS_2D {
                let n = run[i] + d;
                if cells.contains(&n) && seen.insert(n) {
                    run.push(n);
                }
            }
            i += 1;
        }
        if run.len() >= min {
            out.extend(run);
        }
    }
    out
}

/// The cells of `walls` to drop so its diagonal runs are one block thick: a
/// cell where the wall turns (two wall neighbours at right angles, no more),
/// in the crook of a step (the cell across the turn is outside the garden, its
/// other two neighbours inside), on a step (one of the two neighbours turns
/// too, so a plain corner of a garden keeps its block). A cell that one of
/// `fences` runs into stays: a fence only joins a block beside it. Taken in
/// order, so a staircase loses every other cell.
fn thin_wall_steps(owners: &HashMap<Point2D, usize>, walls: &HashSet<Point2D>, fences: &HashSet<Point2D>) -> Vec<Point2D> {
    // Steps are told by the whole line, not what is left of it: dropping one
    // step's cell must not hide the next.
    let line = walls;
    let mut walls = line.clone();
    let turn = |w: &HashSet<Point2D>, c: Point2D| -> Option<(Point2D, Point2D)> {
        let n: Vec<Point2D> = CARDINALS_2D.iter().copied().filter(|d| w.contains(&(c + *d))).collect();
        (n.len() == 2 && n[0] + n[1] != Point2D::new(0, 0)).then(|| (n[0], n[1]))
    };
    let mut sorted: Vec<Point2D> = walls.iter().copied().collect();
    sorted.sort_by_key(|c| (c.x, c.y));
    let mut dropped = Vec::new();
    for c in sorted {
        let Some(&gi) = owners.get(&c) else { continue };
        let Some((a, b)) = turn(&walls, c) else { continue };
        let across = c + a + b;
        let inside = |p: Point2D| owners.get(&p) == Some(&gi) && !walls.contains(&p) && !fences.contains(&p);
        if owners.get(&across) == Some(&gi) || !inside(c - a) || !inside(c - b) {
            continue;
        }
        if turn(line, c + a).is_none() && turn(line, c + b).is_none() {
            continue;
        }
        walls.remove(&c);
        dropped.push(c);
    }
    dropped
}

/// The wall cells of [`plan_walls`] before its diagonals are thinned.
fn wall_cells(gardens: &[Garden], owners: &HashMap<Point2D, usize>, fences: &HashSet<Point2D>, walled: &[bool]) -> HashSet<Point2D> {
    let mut walls: HashSet<Point2D> = HashSet::default();
    for (gi, g) in gardens.iter().enumerate() {
        if !walled[gi] {
            continue;
        }
        for &c in &g.cells {
            if fences.contains(&c) {
                walls.insert(c);
            }
            for d in CARDINALS_2D {
                let n = c + d;
                if fences.contains(&n) && owners.get(&n).is_some_and(|&o| o != gi) {
                    walls.insert(n);
                }
            }
        }
    }
    walls
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_wall_probe_follows_the_longest_back_wall() {
        // An L: a 10-wide core (x 0..10, z 0..6) and a 3-wide wing reaching
        // further back (x 0..3, z 6..10). Away from the road is +z. The
        // longest back wall is the core's x 3..10 run, so the probe lands
        // behind its middle, not behind the bounds centre (x 5) in the wing
        // or the wing's own back wall.
        let rects = [
            Rect2D::new(Point2D::new(0, 0), Point2D::new(10, 6)),
            Rect2D::new(Point2D::new(0, 6), Point2D::new(3, 4)),
        ];
        assert_eq!(behind_back_wall(&rects, Point2D::new(0, 1)), Some(Point2D::new(6, 6)));
        // A plain box: behind the middle of its back wall.
        let rects = [Rect2D::new(Point2D::new(0, 0), Point2D::new(7, 5))];
        assert_eq!(behind_back_wall(&rects, Point2D::new(-1, 0)), Some(Point2D::new(-1, 2)));
    }

    fn garden(house: usize, cells: impl IntoIterator<Item = (i32, i32)>) -> Garden {
        Garden {
            house,
            building: BuildingID(house),
            ring: Ring::Middle,
            cells: cells.into_iter().map(|(x, z)| Point2D::new(x, z)).collect(),
            into: Point2D::new(0, 1),
            gates: Vec::new(),
            doors: Vec::new(),
        }
    }

    #[test]
    fn ground_shut_in_by_gardens_is_shared_out() {
        // A street along z = -1. Gardens 0 (x 0..3) and 1 (x 7..10) run z 0..6,
        // a row of houses across z = 6. Between them, x 3..7: ground shut in
        // by a third garden across its mouth (x 3..7, z 0..2) = a dead pocket
        // (x 3..7, z 2..6). Past x = 10 the ground is open to the street.
        let mut gardens = vec![
            garden(0, (0..3).flat_map(|x| (0..6).map(move |z| (x, z)))),
            garden(1, (7..10).flat_map(|x| (0..6).map(move |z| (x, z)))),
            garden(2, (3..7).flat_map(|x| (0..2).map(move |z| (x, z)))),
        ];
        let blocked = |c: Point2D| c.y >= 6 || c.x < 0 || c.y < -1;
        let street = |c: Point2D| c.y == -1;
        let pockets = dead_zones(&gardens, &blocked, &street);
        assert_eq!(pockets.len(), 1, "{pockets:?}");
        assert_eq!(pockets[0].len(), 16);
        absorb_pockets(&mut gardens, &pockets);
        let owners = garden_owners(&gardens);
        assert!((3..7).all(|x| (2..6).all(|z| owners.contains_key(&Point2D::new(x, z)))));
        // Each cell to its nearest garden: the left column to garden 0, the
        // right to garden 1, the front row to garden 2.
        assert_eq!(owners[&Point2D::new(3, 4)], 0);
        assert_eq!(owners[&Point2D::new(6, 4)], 1);
        assert_eq!(owners[&Point2D::new(5, 2)], 2);
        assert!(dead_zones(&gardens, &blocked, &street).is_empty());
    }

    #[test]
    fn fences_fit_the_ground_outside() {
        // A garden at height 10 (x 0..20, z 0..8), its edge all posts. North
        // of it (z < 0) the ground is level at x < 5, two up at x 5..10, one
        // up at x 10..15, and one up in a single bump at x = 17.
        let owners = garden_owners(&[garden(0, (0..20).flat_map(|x| (0..8).map(move |z| (x, z))))]);
        let line: HashSet<Point2D> =
            owners.keys().copied().filter(|c| c.x == 0 || c.x == 19 || c.y == 0 || c.y == 7).collect();
        let height = |c: Point2D| {
            Some(match (c.y < 0, c.x) {
                (true, 5..=9) => 12,
                (true, 10..=14 | 17) => 11,
                _ => 10,
            })
        };
        let north = |f: &HashSet<Point2D>| (0..20).filter(|&x| f.contains(&Point2D::new(x, 0))).collect::<Vec<i32>>();
        let mut fences = line.clone();
        let raised = fit_to_slopes(&owners, &mut fences, &HashSet::default(), &height, &|_| false);
        assert_eq!(north(&fences), (0..5).chain(10..20).collect::<Vec<_>>());
        assert_eq!(north(&raised), (10..15).collect::<Vec<_>>());
        assert_eq!(raised.len(), 5);
        assert_eq!(fences.len(), line.len() - 5);
        // A garden wall stays as it is.
        let mut fences = line.clone();
        assert!(fit_to_slopes(&owners, &mut fences, &line, &height, &|_| false).is_empty());
        assert_eq!(fences, line);
    }

    #[tokio::test]
    async fn town_wall_needs_no_fence_but_a_gate_does() {
        use crate::geometry::Rect3D;
        let area = Rect3D { origin: Point3D::new(0, 0, 0), size: Point3D::new(40, 128, 40) };
        let mut editor = World::synthetic(area, 64).get_offline_editor();
        // A garden (x 5..25, z 5..15) under the town wall at z = 4: solid wall
        // at x 5..12, a walkway overhanging open ground at x 12..18, a gate
        // at x 18..25.
        let g = garden(1, (5..25).flat_map(|x| (5..15).map(move |z| (x, z))));
        let h = editor.world().get_ocean_floor_height_at(Point2D::new(5, 5)).unwrap();
        let stone = "minecraft:stone_bricks".into();
        for x in 5..25 {
            let claim = if x < 18 { BuildClaim::Wall } else { BuildClaim::Gate };
            editor.world_mut().claim(Point2D::new(x, 4), claim);
            for y in h..h + 8 {
                if x < 12 || y >= h + 5 {
                    editor.place_block(&stone, Point3D::new(x, y, 4)).await;
                }
            }
        }
        let gardens = vec![g];
        let fences = plan_fences(&editor, &gardens, &garden_owners(&gardens), &[]);
        let row: Vec<i32> = (5..25).filter(|&x| fences.contains(&Point2D::new(x, 5))).collect();
        // The west side's line ends against the wall at x = 5; the fence under
        // the walkway and gate reaches one post along the wall to meet it.
        assert_eq!(row, std::iter::once(5).chain(11..25).collect::<Vec<_>>());
        assert!((5..25).all(|x| fences.contains(&Point2D::new(x, 14))), "the open side stays fenced");
    }

    #[test]
    fn wall_staircases_thin_to_one_block_but_corners_stay() {
        // A garden whose north-west edge is a staircase wall from (0, 4) up to
        // (4, 0), plus a plain square corner at the south-west (0, 8).
        let mut owners: HashMap<Point2D, usize> = HashMap::default();
        let mut walls: HashSet<Point2D> = HashSet::default();
        // Staircase: (0,4) (1,4) (1,3) (2,3) (2,2) (3,2) (3,1) (4,1) (4,0).
        let stair = [(0, 4), (1, 4), (1, 3), (2, 3), (2, 2), (3, 2), (3, 1), (4, 1), (4, 0)];
        for &(x, z) in &stair {
            walls.insert(Point2D::new(x, z));
        }
        for x in 0..6 {
            for z in 0..9 {
                let p = Point2D::new(x, z);
                // Inside: south-east of the staircase, plus the wall itself.
                if x + z >= 4 || walls.contains(&p) {
                    owners.insert(p, 0);
                }
            }
        }
        // Square corner: (0,8) with (1,8) and (0,7).
        for p in [(0, 8), (1, 8), (0, 7), (0, 6), (2, 8)] {
            walls.insert(Point2D::new(p.0, p.1));
        }
        let dropped: HashSet<Point2D> = thin_wall_steps(&owners, &walls, &walls).into_iter().collect();
        assert!(!dropped.contains(&Point2D::new(0, 8)), "a square corner keeps its block");
        let left: Vec<Point2D> = walls.iter().copied().filter(|c| !dropped.contains(c)).collect();
        // Thinned cells are the inner ones of each step (x + z == 5), now inside.
        for c in &dropped {
            assert_eq!(c.x + c.y, 5, "dropped {c:?}");
        }
        // The staircase still shuts the garden: every remaining step touches
        // the next at least at a corner.
        let rest: HashSet<Point2D> = left.iter().copied().collect();
        for &(x, z) in &stair {
            let p = Point2D::new(x, z);
            if rest.contains(&p) && p != Point2D::new(4, 0) {
                assert!(
                    [(1, 0), (0, -1), (1, -1)].iter().any(|&(dx, dz)| rest.contains(&(p + Point2D::new(dx, dz)))),
                    "gap after {p:?}"
                );
            }
        }
        assert_eq!(dropped.len(), 4, "dropped {dropped:?}");
        // A fence running into a step from inside keeps that step's block.
        let mut fences = walls.clone();
        fences.insert(Point2D::new(3, 3));
        let dropped = thin_wall_steps(&owners, &walls, &fences);
        assert!(!dropped.contains(&Point2D::new(2, 3)) && !dropped.contains(&Point2D::new(3, 2)), "{dropped:?}");
    }

    #[test]
    fn plot_rolls_per_row_in_the_core_and_always_outside() {
        let seed = Seed(42);
        for lot in 0..50 {
            let row = has_plot(seed, Ring::Core, lot, 0, 0, 0);
            assert!((0..30).all(|c| has_plot(seed, Ring::Core, lot, 0, 0, c) == row));
            assert!(has_plot(seed, Ring::Outer, lot, 0, 0, 3));
        }
        let with = (0..200).filter(|&l| has_plot(seed, Ring::Core, l, 0, 0, 0)).count();
        assert!((40..120).contains(&with), "core rows with plots: {with}/200");
    }
}

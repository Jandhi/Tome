//! Small fittings on a finished ship: capstan, figurehead, boarding ladders, shrouds, trim,
//! windows, anchors, stern lanterns, a ship's boat, deck cargo and an awning.
//!
//! Built last, once the gun ports are cut, so the ship under them is the same with or without.
//! Each fitting is a module that plans its blocks from the [`Site`], or nothing where it does
//! not fit. None knows which others were built: it only sees which cells and which stretches
//! of deck are taken. A new one is a module, an entry in [`Fitting`] and its [`Odds`].

use crate::geometry::Point3D;
use crate::minecraft::BlockForm;
use crate::util::HashSet;

use super::super::palette::ShipPart;
use super::super::tuning;
use super::super::{ShipCtx, ShipDir};
use super::structure::{is_taken, Plan};
use super::{DeckContext, DeckState, SizeTier};

mod anchor;
mod awning;
mod boat;
mod capstan;
mod cargo;
pub mod figurehead;
mod ladders;
mod lanterns;
mod shrouds;
mod trim;
mod windows;

use figurehead::Figurehead;

/// Starboard and port, as the sign of `z` and the way out from there.
const SIDES: [(i32, ShipDir); 2] = [(1, ShipDir::Starboard), (-1, ShipDir::Port)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fitting {
    Trim,
    Shrouds,
    Figurehead,
    Ladders,
    Anchor,
    Windows,
    Lanterns,
    Capstan,
    Boat,
    Awning,
    Cargo,
}

/// The smallest ship a fitting suits, and its chance (percent) by size tier.
#[derive(Debug, Clone, Copy)]
pub struct Odds {
    pub min_ship: i32,
    pub medium: i32,
    pub large: i32,
    pub huge: i32,
}

impl Fitting {
    /// Every fitting, in build order: the ones with one place to be come before the ones that
    /// find themselves a free spot.
    pub const ALL: [Fitting; 11] = [
        Fitting::Trim,
        Fitting::Shrouds,
        Fitting::Figurehead,
        Fitting::Ladders,
        Fitting::Anchor,
        Fitting::Windows,
        Fitting::Lanterns,
        Fitting::Capstan,
        Fitting::Boat,
        Fitting::Awning,
        Fitting::Cargo,
    ];

    /// The name `--fittings` takes and reports print.
    pub fn name(self) -> &'static str {
        match self {
            Fitting::Trim => "trim",
            Fitting::Shrouds => "shrouds",
            Fitting::Figurehead => "figurehead",
            Fitting::Ladders => "ladders",
            Fitting::Anchor => "anchor",
            Fitting::Windows => "windows",
            Fitting::Lanterns => "lanterns",
            Fitting::Capstan => "capstan",
            Fitting::Boat => "boat",
            Fitting::Awning => "awning",
            Fitting::Cargo => "cargo",
        }
    }

    pub fn odds(self) -> Odds {
        match self {
            Fitting::Trim => tuning::TRIM_ODDS,
            Fitting::Shrouds => tuning::SHROUDS_ODDS,
            Fitting::Figurehead => tuning::FIGUREHEAD_ODDS,
            Fitting::Ladders => tuning::LADDERS_ODDS,
            Fitting::Anchor => tuning::ANCHOR_ODDS,
            Fitting::Windows => tuning::WINDOWS_ODDS,
            Fitting::Lanterns => tuning::LANTERNS_ODDS,
            Fitting::Capstan => tuning::CAPSTAN_ODDS,
            Fitting::Boat => tuning::BOAT_ODDS,
            Fitting::Awning => tuning::AWNING_ODDS,
            Fitting::Cargo => tuning::CARGO_ODDS,
        }
    }

    /// Whether it wants the middle of the deck. A ship rolls at most one that does.
    fn fills_middle(self) -> bool {
        matches!(self, Fitting::Capstan | Fitting::Boat)
    }

    fn plan(self, site: &Site) -> Option<Fitted> {
        match self {
            Fitting::Trim => trim::plan(site),
            Fitting::Shrouds => shrouds::plan(site),
            Fitting::Figurehead => figurehead::plan(site),
            Fitting::Ladders => ladders::plan(site),
            Fitting::Anchor => anchor::plan(site),
            Fitting::Windows => windows::plan(site),
            Fitting::Lanterns => lanterns::plan(site),
            Fitting::Capstan => capstan::plan(site),
            Fitting::Boat => boat::plan(site),
            Fitting::Awning => awning::plan(site),
            Fitting::Cargo => cargo::plan(site),
        }
    }
}

/// Which fittings a ship gets: `None` rolls by its size ([`Fitting::odds`]), `Some` forces it
/// on or off. One that does not fit, or that the ship is too small for, is left out even when
/// forced.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Fittings {
    forced: [Option<bool>; Fitting::ALL.len()],
    /// The figurehead to carve instead of rolling one.
    pub figurehead: Option<Figurehead>,
}

impl Fittings {
    /// Exactly these, and no others.
    pub fn only(kinds: &[Fitting]) -> Self {
        let mut forced = [Some(false); Fitting::ALL.len()];
        for &kind in kinds {
            forced[kind as usize] = Some(true);
        }
        Self { forced, figurehead: None }
    }

    /// Carve this figurehead, where it fits.
    pub fn with_figurehead(mut self, figurehead: Figurehead) -> Self {
        self.figurehead = Some(figurehead);
        self
    }
}

/// A fitting as built.
#[derive(Debug, Clone)]
pub struct BuiltFitting {
    pub kind: Fitting,
    /// What it is called in reports: the fitting, or which figurehead.
    pub name: &'static str,
    /// Every cell it set, by local cell. Some are cleared to air: the gap in the rail.
    pub cells: Vec<Point3D>,
    /// Deck cells `(x, z)` nobody can stand on, or that have to stay free to use it.
    pub covered: HashSet<(i32, i32)>,
}

/// What a fitting's module plans.
#[derive(Default)]
struct Fitted {
    plan: Plan,
    /// Deck cells kept free so it can be used.
    keep_free: Vec<(i32, i32)>,
    /// A more telling name than the fitting's own.
    name: Option<&'static str>,
}

/// The finished ship as a fitting sees it.
struct Site<'a> {
    state: &'a DeckState,
    length: i32,
    /// First row above the waterline course, and the weather deck's floor.
    low: i32,
    top: i32,
    /// Mast stations, stern to bow.
    masts: Vec<i32>,
    /// Whether this culture's ships spread awnings.
    awnings: bool,
    /// This ship's roll (0 to 99) for what the fitting looks like.
    style: i32,
    figurehead: Option<Figurehead>,
    ports: HashSet<Point3D>,
    hatches: HashSet<(i32, i32)>,
    /// Cells of the fittings built so far, and the deck they need.
    used: HashSet<Point3D>,
    covered: HashSet<(i32, i32)>,
}

impl Site<'_> {
    /// Outermost half-beam of the ship's side at `(x, y)`, `None` where there is none.
    fn side(&self, x: i32, y: i32) -> Option<i32> {
        self.state.side.get(&(x, y)).map(|s| s.half)
    }

    /// Half-beam of the weather deck at `x`, 0 off its ends. The railing stands on the edge.
    fn half(&self, x: i32) -> i32 {
        usize::try_from(x).ok().and_then(|x| self.state.top_outline.get(x)).copied().unwrap_or(0)
    }

    /// Whether the deck cell `(x, z)` is taken by a structure or a fitting.
    fn taken(&self, x: i32, z: i32) -> bool {
        is_taken(&self.state.structures, x, z) || self.covered.contains(&(x, z))
    }

    /// Whether something can stand at `(x, z)`: open deck inside the rail, off the masts and
    /// the helm, and a step clear of the hatches.
    fn open_deck(&self, x: i32, z: i32) -> bool {
        let hatch = (-1..=1).any(|dx| (-1..=1).any(|dz| self.hatches.contains(&(x + dx, z + dz))));
        let helm = self.state.helm_stand.is_some_and(|h| z.abs() <= 1 && (h.x - 1..=h.x + 3).contains(&x));
        z.abs() < self.half(x) && !hatch && !helm && !(z == 0 && self.masts.contains(&x)) && !self.taken(x, z)
    }

    /// Whether every cell of `plan` is still free.
    fn free(&self, plan: &Plan) -> bool {
        plan.cells().all(|c| !self.used.contains(&c))
    }
}

/// Build the fittings `wish` asks for or the ship rolls, and say which it got.
pub async fn build(
    ctx: &mut ShipCtx<'_>,
    dc: &DeckContext<'_>,
    state: &mut DeckState,
    wish: &Fittings,
) -> Vec<BuiltFitting> {
    // A stream of its own: the rest of the ship is the same whatever its fittings.
    let rng = ctx.rng.fork("fittings");
    let mut built: Vec<BuiltFitting> = Vec::new();
    let mut painted: Vec<(i32, i32)> = Vec::new();
    let (mut used, mut covered) = (HashSet::default(), HashSet::default());
    for kind in Fitting::ALL {
        let odds = kind.odds();
        if dc.hull.length < odds.min_ship {
            continue;
        }
        let chance = match dc.tier {
            SizeTier::Huge => odds.huge,
            SizeTier::Large => odds.large,
            _ => odds.medium,
        };
        let crowded = kind.fills_middle() && built.iter().any(|b| b.kind.fills_middle());
        let rolled = || rng.fork(kind.name()).percent(chance) && !crowded;
        if !wish.forced[kind as usize].unwrap_or_else(rolled) {
            continue;
        }

        for cell in painted.drain(..) {
            if let Some(side) = state.side.get_mut(&cell) {
                side.dark = true;
            }
        }
        let site = Site {
            state,
            length: dc.hull.length,
            low: dc.deck.deck_y + 1,
            top: state.top_y,
            masts: dc.mast_stations.clone(),
            awnings: ctx.data.ship_woods.has_awnings(&ctx.palette.id),
            style: rng.fork(&format!("{} style", kind.name())).rand_i32(100),
            figurehead: wish.figurehead,
            ports: state.gun_ports.iter().map(|(c, _)| *c).collect(),
            hatches: state.hatch_cells.iter().map(|c| (c.x, c.z)).collect(),
            used: std::mem::take(&mut used),
            covered: std::mem::take(&mut covered),
        };
        let fitted = kind.plan(&site);
        (used, covered) = (site.used, site.covered);
        let Some(fitted) = fitted else { continue };

        let cells: Vec<Point3D> = fitted.plan.cells().collect();
        if cells.is_empty() {
            continue;
        }
        fitted.plan.place(ctx, dc, rng.fork(&format!("{} blocks", kind.name()))).await;
        // Two blocks of headroom over the deck.
        let on_deck = cells.iter().filter(|c| (state.top_y + 1..=state.top_y + 2).contains(&c.y)).map(|c| (c.x, c.z));
        let blocked: HashSet<(i32, i32)> = on_deck.chain(fitted.keep_free).collect();
        covered.extend(blocked.iter().copied());
        if kind == Fitting::Shrouds {
            state.rigging.extend(cells.iter().copied());
        }
        if kind == Fitting::Trim {
            // Paint on the planking: others may cut into it.
            painted = cells.iter().map(|c| (c.x, c.y)).collect();
        } else {
            used.extend(cells.iter().copied());
        }
        built.push(BuiltFitting { kind, name: fitted.name.unwrap_or(kind.name()), cells, covered: blocked });
    }
    built
}

fn p(x: i32, y: i32, z: i32) -> Point3D {
    Point3D::new(x, y, z)
}

#[cfg(test)]
mod tests;

//! Deck addition · **Deckhouse**: a small cabin on the open deck between two masts, with a
//! door facing aft and windows. Its walls narrow toward the bow with the deck's edge, under a low
//! curved roof, on some ships with a raised middle. Only built where people can still walk past
//! it on both sides.

use crate::geometry::Point3D;

use super::super::palette::ShipPart;
use super::super::tuning::{
    DECKHOUSE_HALF_WIDTHS, DECKHOUSE_LENGTHS, DECKHOUSE_MAST_GAP, DECKHOUSE_MIN_SHIP, DECKHOUSE_RAISED_ROOF_CHANCE, DECKHOUSE_WALKWAY, DECKHOUSE_WALL,
};
use super::super::{ShipCtx, ShipDir};
use super::structure::{self, Area, DeckSpace, Plan, Planned};
use super::{DeckAddition, DeckContext, DeckState};

pub async fn build(ctx: &mut ShipCtx<'_>, dc: &DeckContext<'_>, state: &mut DeckState) {
    structure::build(ctx, dc, state, DeckAddition::Cabin, plan).await;
}

/// The longest house that fits, as far forward as it goes: its aft end and the half-width at
/// each of its stations.
fn site(deck: &DeckSpace) -> Option<(i32, Vec<i32>)> {
    // The deck's edge, less the railing on it and the walkway: the house narrows with the bow.
    let outline = |aft: i32, length: i32| -> Vec<i32> {
        let mut half = *DECKHOUSE_HALF_WIDTHS.end();
        let mut halves: Vec<i32> = (aft..aft + length)
            .map(|x| {
                half = half.min(deck.half(x) - 1 - DECKHOUSE_WALKWAY);
                half
            })
            .collect();
        // Rounded ends, more so toward the bow.
        let n = halves.len();
        for (i, cut) in [(0, 1), (n - 2, 1), (n - 1, 2)] {
            halves[i] = (halves[i] - cut).max(1);
        }
        halves
    };
    DECKHOUSE_LENGTHS.rev().find_map(|length| {
        deck.masts.windows(2).rev().find_map(|gap| {
            let (first, last) = (gap[0] + 1 + DECKHOUSE_MAST_GAP, gap[1] - DECKHOUSE_MAST_GAP - length);
            (first..=last).rev().find_map(|aft| {
                let halves = outline(aft, length);
                let wide = halves[1..halves.len() - 2].iter().all(|h| h >= DECKHOUSE_HALF_WIDTHS.start());
                let free = (aft..).zip(&halves).all(|(x, &h)| (-h..=h).all(|z| !deck.taken(x, z)));
                (wide && free).then_some((aft, halves))
            })
        })
    })
}

fn plan(deck: &DeckSpace) -> Option<Planned> {
    if deck.length < DECKHOUSE_MIN_SHIP {
        return None;
    }
    let (aft, halves) = site(deck)?;
    let (length, half) = (halves.len() as i32, *halves.iter().max()?);
    let area = Area { aft, fore: aft + length - 1, half };
    let at = |x: i32| usize::try_from(x - aft).ok().and_then(|i| halves.get(i)).copied().unwrap_or(-1);
    let inside = |x: i32, z: i32| z.abs() <= at(x);
    let raised = deck.style < DECKHOUSE_RAISED_ROOF_CHANCE;

    let y = deck.top_y;
    let roof = y + DECKHOUSE_WALL + 1;
    let mut plan = Plan::default();
    plan.walls(&area, y, DECKHOUSE_WALL, ShipPart::Topside, |_, x, z| inside(x, z));

    // A cambered roof: a low trim edge, then the planking a half step up.
    // Steps from the edge of the roof, 1 on it.
    let depth = |x: i32, z: i32| {
        let within = |d: i32| (-d..=d).all(|i| inside(x + i, z + d - i.abs()) && inside(x + i, z + i.abs() - d));
        (0..3).take_while(|&d| within(d)).count()
    };
    for (x, z) in area.cells().filter(|&(x, z)| inside(x, z)) {
        let at = Point3D::new(x, roof, z);
        match depth(x, z) {
            1 => plan.slab(at, ShipPart::Trim),
            d if raised && d >= 3 => {
                plan.block(at, ShipPart::Trim);
                plan.slab(at + Point3D::new(0, 1, 0), ShipPart::Trim);
            }
            _ => plan.block(at, ShipPart::Topside),
        }
    }

    let door = Point3D::new(aft, y + 1, 0);
    plan.door(door, ShipDir::Bow);
    Some(Planned {
        plan,
        size: Point3D::new(length, DECKHOUSE_WALL + 1, 2 * half + 1),
        covered: area.cells().filter(|&(x, z)| inside(x, z)).collect(),
        approach: vec![(aft - 1, 0)],
        door,
        upper_door: None,
    })
}

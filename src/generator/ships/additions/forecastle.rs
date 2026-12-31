//! Deck addition · **Forecastle**: a low house over the bow, from just ahead of the foremast
//! to the tip of the prow, its walls following the narrowing deck. A door faces aft, and a
//! ladder beside it climbs to a railed top.

use crate::geometry::Point3D;
use crate::util::HashSet;

use super::super::palette::ShipPart;
use super::super::tuning::{FORECASTLE_MIN_LENGTH, FORECASTLE_MIN_SHIP, FORECASTLE_MIN_WIDTH, FORECASTLE_WALL};
use super::super::{ShipCtx, ShipDir};
use super::structure::{self, DeckSpace, Plan, Planned};
use super::{DeckAddition, DeckContext, DeckState};

pub async fn build(ctx: &mut ShipCtx<'_>, dc: &DeckContext<'_>, state: &mut DeckState) {
    structure::build(ctx, dc, state, DeckAddition::Forecastle, plan).await;
}

fn plan(deck: &DeckSpace) -> Option<Planned> {
    if deck.length < FORECASTLE_MIN_SHIP {
        return None;
    }
    // One clear station between the foremast and the door.
    let aft = deck.masts.last()? + 2;
    // The walls stand on the prow's rim, one outside its deck.
    let rim = |x: i32| deck.prow.iter().find(|p| p.0 == x).map_or(0, |p| p.1 + 1);
    let half = |x: i32| if x < aft { 0 } else { deck.half(x).max(rim(x)) };
    let fore = (aft..).take_while(|&x| half(x) >= 2).last()?;
    let (length, width) = (fore - aft + 1, 2 * half(aft) + 1);
    if length < FORECASTLE_MIN_LENGTH || width < FORECASTLE_MIN_WIDTH {
        return None;
    }
    // The ladder stands beside the door, inside the railing.
    let ladder = (half(aft) - 1).min(deck.half(aft - 1) - 1).min(2);
    if ladder < 1 {
        return None;
    }

    let y = deck.top_y;
    let roof = y + FORECASTLE_WALL + 1;
    let inside = |x: i32, z: i32| x <= fore && z.abs() <= half(x);
    let mut plan = Plan::default();
    let mut covered = HashSet::default();
    for x in aft..=fore {
        for z in -half(x)..=half(x) {
            covered.insert((x, z));
            let edge = !inside(x - 1, z) || !inside(x + 1, z) || !inside(x, z - 1) || !inside(x, z + 1);
            if !edge {
                plan.top_slab(Point3D::new(x, roof, z), ShipPart::Deck);
                continue;
            }
            let side = z.abs() == half(x);
            let window = if side { x > aft && x < fore && (x - aft) % 2 == 1 } else { z % 2 == 0 };
            plan.block(Point3D::new(x, y, z), ShipPart::Trim);
            for h in 1..=FORECASTLE_WALL {
                let at = Point3D::new(x, y + h, z);
                if h < FORECASTLE_WALL {
                    plan.block(at, ShipPart::Topside);
                } else if window {
                    plan.fixed(at, "glass_pane");
                } else {
                    plan.block(at, ShipPart::Trim);
                }
            }
            plan.block(Point3D::new(x, roof, z), ShipPart::Trim);
            plan.fence(Point3D::new(x, roof + 1, z));
        }
    }

    let door = Point3D::new(aft, y + 1, 0);
    plan.door(door, ShipDir::Bow);
    for h in y + 1..=roof {
        plan.ladder(Point3D::new(aft - 1, h, ladder), ShipDir::Stern);
    }
    plan.gap(Point3D::new(aft, roof + 1, ladder));
    // A lantern at the tip.
    plan.fixed(Point3D::new(fore, roof + 2, 0), "lantern");

    Some(Planned {
        plan,
        size: Point3D::new(length, FORECASTLE_WALL + 1, width),
        covered,
        approach: vec![(aft - 1, 0), (aft - 1, ladder)],
        door,
        upper_door: None,
    })
}

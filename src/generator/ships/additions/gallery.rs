//! Deck addition · **Stern gallery**: a raised cabin at the stern whose sides carry on up from
//! the hull's, so it narrows with the ship. Its walls lean out over the water, windows run
//! around it, and its roof is a railed poop deck reached by a ladder beside the door. On big
//! ships it steps up a second tier toward the stern, and where there is room that tier can be a
//! whole second storey, its door opening onto the lower roof.

use crate::geometry::Point3D;

use super::super::palette::ShipPart;
use super::super::tuning::{GALLERY_LENGTHS, GALLERY_MIN_SHIP, GALLERY_STOREY_MIN_LENGTH, GALLERY_TWO_TIER_SHIP};
use super::super::{ShipCtx, ShipDir};
use super::structure::{self, Area, DeckSpace, Plan, Planned};
use super::{DeckAddition, DeckContext, DeckState};

pub async fn build(ctx: &mut ShipCtx<'_>, dc: &DeckContext<'_>, state: &mut DeckState) {
    structure::build(ctx, dc, state, DeckAddition::Gallery, plan).await;
}

const AROUND: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

fn plan(deck: &DeckSpace) -> Option<Planned> {
    if deck.length < GALLERY_MIN_SHIP {
        return None;
    }
    // From the stern to one clear station short of the aft mast.
    let fore = (deck.masts.first()? - 2).min(*GALLERY_LENGTHS.end() - 1);
    if fore + 1 < *GALLERY_LENGTHS.start() || (0..=fore).any(|x| deck.half(x) < 2) {
        return None;
    }
    // Wall rows at each station: the upper tier has one more, or a second storey's three.
    let upper_end = fore - ((fore + 1) * 2 / 5).max(3);
    let storey = deck.tall_gallery && upper_end + 2 >= GALLERY_STOREY_MIN_LENGTH;
    let upper_rows = if storey {
        5
    } else if deck.length >= GALLERY_TWO_TIER_SHIP {
        3
    } else {
        2
    };
    let rows = |x: i32| if x <= upper_end { upper_rows } else { 2 };
    // Each row follows the deck edge under it; from the second row up it leans out and aft.
    let inside = |h: i32, x: i32, z: i32| {
        let lean = if h >= 2 { 1 } else { 0 };
        // Rounded corners at the stern.
        let round = if x < 0 { 1 } else { 0 };
        (-lean..=fore).contains(&x) && h <= rows(x) && z.abs() <= deck.half(x.max(0)) + lean - round
    };

    let y = deck.top_y;
    let half = (0..=fore).map(|x| deck.half(x)).max()? + 1;
    let area = Area { aft: -1, fore, half };
    let mut plan = Plan::default();
    for (x, z) in area.cells().filter(|&(x, z)| inside(0, x, z)) {
        if AROUND.iter().any(|(dx, dz)| !inside(0, x + dx, z + dz)) {
            plan.block(Point3D::new(x, y, z), ShipPart::Trim);
        }
    }
    plan.walls(&area, y, upper_rows, ShipPart::Trim, inside);
    if storey {
        for (x, z) in area.cells().filter(|&(x, z)| inside(3, x, z)) {
            if AROUND.iter().all(|(dx, dz)| inside(3, x + dx, z + dz)) {
                plan.top_slab(Point3D::new(x, y + 3, z), ShipPart::Deck);
            }
        }
    }

    // The poop deck: a railing along the sides, a solid board across the stern.
    let ladder = 1;
    let up = if storey { ladder } else { 0 };
    for (x, z) in area.cells().filter(|&(x, z)| inside(rows(x), x, z)) {
        let roof = y + rows(x) + 1;
        let out = |dx: i32, dz: i32| !inside(rows(x), x + dx, z + dz);
        if !AROUND.iter().any(|&(dx, dz)| out(dx, dz)) {
            plan.top_slab(Point3D::new(x, roof, z), ShipPart::Deck);
            continue;
        }
        plan.block(Point3D::new(x, roof, z), ShipPart::Trim);
        if x <= 0 && out(-1, 0) {
            plan.block(Point3D::new(x, roof + 1, z), ShipPart::Topside);
            plan.slab(Point3D::new(x, roof + 2, z), ShipPart::Trim);
        } else if x == fore && z == ladder || upper_rows > 2 && x == upper_end && z == up {
            // The way up, and on to the upper tier.
        } else {
            plan.fence(Point3D::new(x, roof + 1, z));
        }
    }
    let stern_top = y + rows(-1) + 1;
    plan.block(Point3D::new(-1, stern_top + 2, 0), ShipPart::Trim);
    plan.fixed(Point3D::new(-1, stern_top + 3, 0), "lantern");
    let upper_door = storey.then_some(Point3D::new(upper_end, y + 4, 0));
    if let Some(door) = upper_door {
        plan.door(door, ShipDir::Stern);
        for h in y + 4..=y + upper_rows + 1 {
            plan.ladder(Point3D::new(upper_end + 1, h, up), ShipDir::Bow);
        }
    } else if upper_rows > 2 {
        plan.stairs(Point3D::new(upper_end + 1, y + 4, 0), ShipPart::Deck, ShipDir::Stern, false);
    }
    for h in y + 1..=y + rows(fore) + 1 {
        plan.ladder(Point3D::new(fore + 1, h, ladder), ShipDir::Bow);
    }

    let door = Point3D::new(fore, y + 1, 0);
    plan.door(door, ShipDir::Stern);
    Some(Planned {
        plan,
        size: Point3D::new(fore + 1, rows(-1) + 1, 2 * half + 1),
        covered: area.cells().filter(|&(x, z)| inside(1, x, z) || inside(2, x, z)).collect(),
        approach: vec![(fore + 1, 0), (fore + 1, ladder)],
        door,
        upper_door,
    })
}

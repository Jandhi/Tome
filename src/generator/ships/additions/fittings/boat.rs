//! Fitting · **Ship's boat** — a rowing boat stowed on the open deck, as near the middle as
//! there is room to walk round it.

use super::*;

pub(super) fn plan(site: &Site) -> Option<Fitted> {
    let y = site.top + 1;
    let mid = site.length / 2;
    let fits = |x: i32, z: i32| (-4..=4).all(|dx| (-2..=2).all(|dz| site.open_deck(x + dx, z + dz)));
    let (x, z) = (4..site.length - 4)
        .flat_map(|x| (-4..=4).map(move |z: i32| (x, z)))
        .filter(|&(x, z)| fits(x, z))
        // Off the centreline where it can be, which stays the way fore and aft.
        .min_by_key(|&(x, z)| ((x - mid).abs() - z.abs(), x, z))?;
    let mut plan = Plan::default();
    for dx in -2..=2 {
        plan.stairs(p(x + dx, y, z + 1), ShipPart::Topside, ShipDir::Starboard, false);
        plan.stairs(p(x + dx, y, z - 1), ShipPart::Topside, ShipDir::Port, false);
        // The thwarts.
        plan.slab(p(x + dx, y, z), if dx % 2 == 0 { ShipPart::Topside } else { ShipPart::Trim });
    }
    plan.block(p(x + 3, y, z), ShipPart::Topside);
    plan.stairs(p(x - 3, y, z), ShipPart::Topside, ShipDir::Stern, false);
    site.free(&plan).then(|| Fitted { plan, ..Fitted::default() })
}

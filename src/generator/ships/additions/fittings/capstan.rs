//! Fitting · **Capstan** — a drum with four bars on the centreline, with room to walk round.

use super::*;

pub(super) fn plan(site: &Site) -> Option<Fitted> {
    let (aft, fore) = (*site.masts.first()?, *site.masts.last()?);
    let mid = (aft + fore) / 2;
    let fits = |x: i32| (-2..=2).all(|dx| (-2..=2).all(|z| site.open_deck(x + dx, z)));
    let x = (2..site.length - 2).filter(|&x| fits(x)).min_by_key(|x| ((x - mid).abs(), *x))?;
    let y = site.top;
    let mut plan = Plan::default();
    plan.block(p(x, y + 1, 0), ShipPart::Mast);
    plan.block(p(x, y + 2, 0), ShipPart::Mast);
    plan.slab(p(x, y + 3, 0), ShipPart::Trim);
    let bars = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    for (dx, z) in bars {
        plan.fence(p(x + dx, y + 2, z));
    }
    site.free(&plan).then(|| Fitted { plan, ..Fitted::default() })
}

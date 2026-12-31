//! Fitting · **Stern lanterns** — on posts along the rail at the stern.

use super::*;

pub(super) fn plan(site: &Site) -> Option<Fitted> {
    let half = site.half(0);
    if half < 1 || (-half..=half).any(|z| site.taken(0, z)) {
        return None;
    }
    let mut plan = Plan::default();
    // The boom of a spanker swings over the middle one.
    let boom = site.state.masts.as_ref().is_some_and(|m| m.masts.iter().any(|m| m.spanker.is_some()));
    let posts: &[i32] = if boom { &[-1, 1] } else { &[-1, 0, 1] };
    for z in posts.iter().map(|s| s * half) {
        plan.block(p(0, site.top + 2, z), ShipPart::Trim);
        plan.fixed(p(0, site.top + 3, z), "lantern");
    }
    site.free(&plan).then(|| Fitted { plan, ..Fitted::default() })
}

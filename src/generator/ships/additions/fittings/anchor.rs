//! Fitting · **Anchors** — one hung on a chain against each bow.

use super::*;

pub(super) fn plan(site: &Site) -> Option<Fitted> {
    // From three quarters of the way forward, the first spot clear of the gun ports.
    for x in site.length * 3 / 4..site.length - 1 {
        for shank in [2, 1] {
            let flukes = site.top - 1 - shank;
            if flukes < site.low {
                continue;
            }
            let reach = |x: i32| (flukes..=site.top).filter_map(|y| site.side(x, y)).max();
            // Flat enough a stretch of side for the flukes to lie against.
            let (Some(aft), Some(at), Some(fore)) = (reach(x - 1), reach(x), reach(x + 1)) else { continue };
            if aft - fore > 1 || at < 2 || site.taken(x, site.half(x)) {
                continue;
            }
            let out = aft.max(at).max(fore) + 1;
            let covers_port = site.ports.iter().any(|c| {
                (c.x == x && (flukes..=site.top).contains(&c.y)) || ((c.x - x).abs() == 1 && c.y == flukes)
            });
            if covers_port {
                continue;
            }
            let mut plan = Plan::default();
            for (s, _) in SIDES {
                // The beam it hangs from, back to the side.
                for z in site.side(x, site.top).unwrap_or(at) + 1..=out {
                    plan.block(p(x, site.top, s * z), ShipPart::Trim);
                }
                let z = s * out;
                plan.fixed_state(p(x, site.top - 1, z), "iron_chain", None, &[("axis", "y")]);
                for y in flukes + 1..site.top - 1 {
                    plan.fixed(p(x, y, z), "polished_blackstone_wall");
                }
                plan.fixed(p(x, flukes, z), "polished_blackstone");
                for (dx, dir) in [(1, ShipDir::Bow), (-1, ShipDir::Stern)] {
                    plan.fixed_state(p(x + dx, flukes, z), "polished_blackstone_stairs", Some(dir), &[("half", "bottom")]);
                }
            }
            if site.free(&plan) {
                return Some(Fitted { plan, ..Fitted::default() });
            }
        }
    }
    None
}

//! Fitting · **Trim** — a dark band along each row of gun ports, round the stern as well.

use super::*;

pub(super) fn plan(site: &Site) -> Option<Fitted> {
    let rows: HashSet<i32> = site.ports.iter().map(|c| c.y).collect();
    let mut plan = Plan::default();
    for (&(x, y), side) in &site.state.side {
        if !side.plain || !rows.contains(&y) {
            continue;
        }
        let ends = if x == 0 { -side.half..=side.half } else { side.half..=side.half };
        for z in ends {
            for z in [z, -z] {
                let at = p(x, y, z);
                if site.ports.contains(&at) {
                    continue;
                }
                if z.abs() == side.half {
                    plan.block(at, ShipPart::Trim);
                } else {
                    // Between its corners the stern rakes on stairs, their full face outward.
                    plan.stairs(at, ShipPart::Trim, ShipDir::Stern, true);
                }
            }
        }
    }
    Some(Fitted { plan, ..Fitted::default() })
}

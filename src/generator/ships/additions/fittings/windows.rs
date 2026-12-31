//! Fitting · **Windows** — glass with shutters in place of every other gun port.

use super::*;

pub(super) fn plan(site: &Site) -> Option<Fitted> {
    let mut plan = Plan::default();
    for &(c, dir) in &site.state.gun_ports {
        if (c.x / tuning::GUN_PORT_STEP) % 2 != 0 || site.used.contains(&c) {
            continue;
        }
        let out = p(c.x, c.y, c.z + c.z.signum());
        if site.used.contains(&out) {
            continue;
        }
        plan.fixed(c, "glass_pane");
        for dx in [-1, 1] {
            let shutter = p(c.x + dx, c.y, out.z);
            let behind = site.state.side.get(&(c.x + dx, c.y)).filter(|s| s.plain && s.half == c.z.abs());
            if let Some(side) = behind.filter(|_| !site.used.contains(&shutter)) {
                // The other wood than the planking behind, so they show.
                plan.shutter(shutter, if side.dark { ShipPart::Topside } else { ShipPart::Trim }, dir);
            }
        }
    }
    Some(Fitted { plan, ..Fitted::default() })
}

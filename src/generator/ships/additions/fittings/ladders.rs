//! Fitting · **Boarding ladders** — one down each side amidships, from a gap in the rail to
//! the water. Each follows the hull: down the planking, and a step in at every ledge where the
//! side narrows towards the rail. The biggest ships light the gap.

use super::*;

pub(super) fn plan(site: &Site) -> Option<Fitted> {
    // From the waterline course up.
    let rows = site.low - 1..=site.top;
    let mid = site.length / 2;
    // Against the planking, or in place of a ledge.
    let rung = |x: i32, y: i32| site.state.side.get(&(x, y)).map(|s| s.half + i32::from(s.plain));
    let fits = |x: i32| {
        let half = site.half(x);
        site.ports.iter().all(|c| c.x != x)
            && site.masts.iter().all(|m| (x - m).abs() > 4)
            // The side as wide a block either way.
            && rows.clone().all(|y| site.side(x, y).is_some() && (-1..=1).all(|dx| site.side(x + dx, y) == site.side(x, y)))
            // Climbable: from one row to the next it goes straight up or a block in.
            && (site.low..=site.top).all(|y| matches!((rung(x, y - 1), rung(x, y)), (Some(a), Some(b)) if a == b || a == b + 1))
            && rung(x, site.top) == Some(half + 1)
            && half >= 3
            && (-1..=1).all(|dx| site.half(x + dx) == half)
            && SIDES.iter().all(|(s, _)| {
                (0..=1).all(|dz| !site.taken(x, s * (half - dz))) && site.open_deck(x, s * (half - 1))
            })
    };
    let x = (1..site.length - 1).filter(|&x| fits(x)).min_by_key(|x| ((x - mid).abs(), *x))?;
    let rail = site.half(x);
    let mut fitted = Fitted::default();
    let plan = &mut fitted.plan;
    for (s, dir) in SIDES {
        for y in rows.clone() {
            plan.ladder(p(x, y, s * rung(x, y)?), dir);
        }
        for h in 1..=2 {
            plan.fixed(p(x, site.top + h, s * rail), "air");
        }
        if site.length >= tuning::LADDER_LANTERNS_MIN_SHIP {
            for dx in [-1, 1] {
                plan.block(p(x + dx, site.top + 2, s * rail), ShipPart::Trim);
                plan.fixed(p(x + dx, site.top + 3, s * rail), "lantern");
            }
        }
        fitted.keep_free.push((x, s * (rail - 1)));
    }
    site.free(&fitted.plan).then_some(fitted)
}

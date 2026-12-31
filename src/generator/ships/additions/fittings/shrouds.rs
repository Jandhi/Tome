//! Fitting · **Shrouds** — rigging from the rail up to each mast, under its platform: one line
//! abreast of the mast and one from a little aft that closes on it.

use super::*;

/// How far aft of the mast the second line starts.
const SPREAD: i32 = 3;

pub(super) fn plan(site: &Site) -> Option<Fitted> {
    let masts = &site.state.masts.as_ref()?.masts;
    let mut plan = Plan::default();
    for mast in masts {
        let head = mast.nests.first().map_or(mast.height * 2 / 3, |n| n.floor[0].y) - 1;
        // The spanker swings where the aft line would run.
        let feet: &[i32] = if mast.spanker.is_some() { &[0] } else { &[SPREAD, 0] };
        for &aft in feet {
            let foot = mast.base_x - aft;
            let half = site.half(foot);
            let start = site.top + 3;
            if half < 2 || head <= start || SIDES.iter().any(|(s, _)| site.taken(foot, s * half)) {
                continue;
            }
            for (s, _) in SIDES {
                // The same climb for every step inboard, so the line runs straight.
                let at = |step: i32| start + (head - start) * step / half;
                let line: Vec<(i32, i32)> =
                    (0..half).flat_map(|step| (at(step)..=at(step + 1)).map(move |y| (half - step, y))).collect();
                let mut x = foot;
                for (i, &(z, y)) in line.iter().enumerate() {
                    let next = foot + aft * i as i32 / line.len() as i32;
                    if next != x {
                        plan.fence(p(x, y, s * z));
                        x = next;
                    }
                    plan.fence(p(x, y, s * z));
                }
            }
        }
    }
    site.free(&plan).then(|| Fitted { plan, ..Fitted::default() })
}

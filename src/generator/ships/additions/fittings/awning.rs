//! Fitting · **Awning** — striped canvas on four posts between two masts, for the cultures
//! that spread them (`data/ships.yaml`).

use super::*;

/// Blocks from the middle to the posts, and headroom under the canvas.
const HALF: i32 = 2;
const HEADROOM: i32 = 2;

pub(super) fn plan(site: &Site) -> Option<Fitted> {
    if !site.awnings {
        return None;
    }
    site.masts.windows(2).find_map(|pair| {
        let mid = (pair[0] + pair[1]) / 2;
        let xs = mid - HALF..=mid + HALF;
        let corners = [(-HALF, -HALF), (-HALF, HALF), (HALF, -HALF), (HALF, HALF)].map(|(dx, z)| (mid + dx, z));
        let clear = !xs.contains(&pair[0])
            && !xs.contains(&pair[1])
            && corners.iter().all(|&(x, z)| site.open_deck(x, z))
            && xs.clone().all(|x| (-HALF..=HALF).all(|z| !is_taken(&site.state.structures, x, z)));
        if !clear {
            return None;
        }
        let mut plan = Plan::default();
        for (x, z) in corners {
            for h in 1..=HEADROOM {
                plan.fence(p(x, site.top + h, z));
            }
        }
        for x in xs {
            let stripe = if (x - mid) % 2 == 0 { "white_wool" } else { "red_wool" };
            for z in -HALF..=HALF {
                plan.fixed(p(x, site.top + HEADROOM + 1, z), stripe);
            }
        }
        site.free(&plan).then(|| Fitted { plan, ..Fitted::default() })
    })
}

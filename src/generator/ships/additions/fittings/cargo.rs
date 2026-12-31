//! Fitting · **Deck cargo** — barrels, a crate and a bale in heaps along the rail.

use super::*;

/// Blocks between heaps on one side, and between the last heap on either side.
const SPACING: i32 = 11;
const STAGGER: i32 = 5;

pub(super) fn plan(site: &Site) -> Option<Fitted> {
    let y = site.top + 1;
    let mut plan = Plan::default();
    let mut last = [i32::MIN / 2; 2];
    for x in 4..site.length - 5 {
        for (side, (s, _)) in SIDES.into_iter().enumerate() {
            let z = site.half(x) - 1;
            // The heap is two deep; the third row leaves the way past.
            let open = z >= 4 && (0..=2).all(|dx| (0..=2).all(|dz| site.open_deck(x + dx, s * (z - dz))));
            if !open || x - last[side] < SPACING || x - last[1 - side] < STAGGER {
                continue;
            }
            last[side] = x;
            for (dx, h) in [(0, 0), (1, 0), (1, 1)] {
                plan.fixed_state(p(x + dx, y + h, s * z), "barrel", None, &[("facing", "up")]);
            }
            plan.block(p(x + 2, y, s * z), ShipPart::Trim);
            plan.form(p(x + 2, y + 1, s * z), ShipPart::Trim, BlockForm::Trapdoor, Some(ShipDir::Bow), &[("half", "bottom")]);
            plan.fixed(p(x + 1, y, s * (z - 1)), "hay_block");
        }
    }
    site.free(&plan).then(|| Fitted { plan, ..Fitted::default() })
}

//! Fitting · **Figurehead** — a carving that grows out of the stem and sweeps up under the
//! bowsprit.

use super::*;
use ShipDir::{Bow, Stern};
use ShipPart::{Topside, Trim};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Figurehead {
    Dragon,
    Mermaid,
    Eagle,
    Scroll,
}

impl Figurehead {
    /// By name, with how often each is carved (percent).
    pub const ALL: [(&'static str, Figurehead, i32); 4] = [
        ("dragon", Figurehead::Dragon, 35),
        ("eagle", Figurehead::Eagle, 30),
        ("scroll", Figurehead::Scroll, 20),
        ("mermaid", Figurehead::Mermaid, 15),
    ];

    fn roll(style: i32) -> Self {
        let mut left = style;
        for (_, figure, share) in Self::ALL {
            if left < share {
                return figure;
            }
            left -= share;
        }
        Figurehead::Scroll
    }

    /// Rows it needs between the waterline course and the spar. A ship's sides are 2 to 4 high
    /// whatever its length; the mermaid's tail also takes the waterline course, just clear of
    /// the water.
    fn rows(self) -> i32 {
        if self == Figurehead::Mermaid { 4 } else { 3 }
    }
}

pub(super) fn plan(site: &Site) -> Option<Fitted> {
    let prow = site.state.bowsprit.as_ref()?;
    // The stem's tip, where the spar leaves the hull.
    let x = prow.prow_bevel.iter().map(|c| c.local.x).chain(prow.prow.iter().map(|c| c.x)).max()?;
    let rows = site.top - site.low;
    let mut figure = site.figurehead.unwrap_or_else(|| Figurehead::roll(site.style));
    if rows < figure.rows() {
        figure = Figurehead::Scroll;
    }
    if rows < figure.rows() {
        return None;
    }
    let carving = Carving { site, x, y: site.top };
    let plan = match figure {
        Figurehead::Dragon => carving.dragon(),
        Figurehead::Mermaid => carving.mermaid(),
        Figurehead::Eagle => carving.eagle(),
        Figurehead::Scroll => carving.scroll(),
    };
    let name = Figurehead::ALL.iter().find(|(_, f, _)| *f == figure).map(|(name, ..)| *name);
    site.free(&plan).then(|| Fitted { plan, name, ..Fitted::default() })
}

struct Carving<'a, 'b> {
    site: &'a Site<'b>,
    /// The stem's tip and the row of the spar over it.
    x: i32,
    y: i32,
}

impl Carving<'_, '_> {
    /// The knee: timbers from the stem out to `reach` past its tip, per row down from the spar.
    fn knee(&self, reaches: &[i32]) -> Plan {
        let mut plan = Plan::default();
        for (y, reach) in (self.site.low..self.y).rev().zip(reaches) {
            let to = self.x + reach;
            let stem = (0..=self.x).rev().find(|&x| self.site.side(x, y).is_some()).unwrap_or(self.x);
            for x in stem + 1..=to {
                plan.block(p(x, y, 0), Trim);
            }
            if to >= stem {
                plan.stairs(p(to + 1, y, 0), Trim, Stern, true);
            }
        }
        plan
    }

    /// The cell `dx` past the stem's tip and `down` rows under the spar.
    fn at(&self, dx: i32, down: i32, z: i32) -> Point3D {
        p(self.x + dx, self.y - down, z)
    }

    fn eyes(&self, plan: &mut Plan, dx: i32, down: i32) {
        for (s, dir) in SIDES {
            plan.form(self.at(dx, down, s), Trim, BlockForm::Button, Some(dir), &[("face", "wall")]);
        }
    }

    /// Its mouth open.
    fn dragon(&self) -> Plan {
        let mut plan = self.knee(&[0, 1, 0, -1]);
        plan.stairs(self.at(1, 1, 0), Trim, Bow, false);
        plan.block(self.at(2, 2, 0), Topside);
        plan.stairs(self.at(2, 1, 0), Trim, Stern, false);
        plan.stairs(self.at(2, 3, 0), Topside, Stern, true);
        for (dx, down) in [(3, 2), (4, 2), (3, 3)] {
            plan.slab(self.at(dx, down, 0), Topside);
        }
        self.eyes(&mut plan, 2, 2);
        for (s, dir) in SIDES {
            plan.shutter(self.at(1, 2, s), Trim, dir);
        }
        plan
    }

    /// Leaning out over the water, arms back, tail along the stem.
    fn mermaid(&self) -> Plan {
        let mut plan = self.knee(&[0, 0, 0, -1]);
        plan.block(self.at(2, 1, 0), Topside);
        plan.stairs(self.at(1, 1, 0), Trim, Bow, false);
        plan.block(self.at(1, 2, 0), Trim);
        plan.stairs(self.at(2, 2, 0), Topside, Stern, true);
        plan.block(self.at(1, 3, 0), Topside);
        plan.stairs(self.at(1, 4, 0), Topside, Stern, true);
        plan.block(self.at(0, 4, 0), Topside);
        plan.stairs(self.at(0, 5, 0), Topside, Stern, true);
        plan.block(self.at(-1, 5, 0), Topside);
        for (s, dir) in SIDES {
            plan.shutter(self.at(1, 2, s), Topside, dir);
            plan.shutter(self.at(0, 2, s), Topside, dir);
        }
        plan
    }

    /// Its wings folded along the hull.
    fn eagle(&self) -> Plan {
        let mut plan = self.knee(&[0, 0, 0, -1]);
        for (dx, down) in [(1, 1), (2, 1), (1, 2)] {
            plan.block(self.at(dx, down, 0), Topside);
        }
        plan.stairs(self.at(3, 1, 0), Trim, Stern, true);
        plan.stairs(self.at(2, 2, 0), Topside, Stern, true);
        plan.stairs(self.at(1, 3, 0), Topside, Stern, true);
        self.eyes(&mut plan, 2, 1);
        for (s, dir) in SIDES {
            for (down, back, front) in [(1, 3, 1), (2, 4, 0), (3, 5, -2)] {
                for dx in -back..=front {
                    let half = self.site.side(self.x + dx, self.y - down).unwrap_or(0);
                    // Never over a gun port.
                    if !self.site.ports.contains(&self.at(dx, down, s * half)) {
                        plan.shutter(self.at(dx, down, s * (half + 1)), Trim, dir);
                    }
                }
            }
        }
        plan
    }

    /// Curling forward round a pale boss.
    fn scroll(&self) -> Plan {
        let mut plan = self.knee(&[0, 0, 0, -1]);
        for (dx, down) in [(1, 1), (2, 1), (3, 2), (2, 3)] {
            plan.block(self.at(dx, down, 0), Trim);
        }
        plan.block(self.at(1, 2, 0), Topside);
        plan.block(self.at(2, 2, 0), Topside);
        plan.stairs(self.at(3, 1, 0), Trim, Stern, false);
        plan.stairs(self.at(3, 3, 0), Trim, Stern, true);
        plan.stairs(self.at(1, 3, 0), Trim, Bow, true);
        self.eyes(&mut plan, 2, 2);
        plan
    }
}

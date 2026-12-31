//! Deck addition · **Chain on the straight rigging** — for ships that roll
//! one of the chain riggings ([`RiggingMaterial`]).
//!
//! All rigging is built in fence first. A chain is one straight piece that never links up
//! sideways, so only runs that go straight up or straight along are swapped for it, once every
//! line is in place. The steps and corners hold them together: they stay fence, or turn to iron
//! bars.

use crate::geometry::{Cardinal, Point3D};
use crate::minecraft::Block;
use crate::util::HashMap;

use super::super::tuning::MIN_CHAIN_RUN;
use super::super::{ShipCtx, ShipDir};
use super::{DeckContext, DeckState, RiggingMaterial};

const AXES: [Point3D; 3] = [Point3D { x: 1, y: 0, z: 0 }, Point3D { x: 0, y: 1, z: 0 }, Point3D { x: 0, y: 0, z: 1 }];

/// The ship's four level directions and the way each points.
const LEVEL: [(ShipDir, Point3D); 4] = [
    (ShipDir::Bow, Point3D { x: 1, y: 0, z: 0 }),
    (ShipDir::Stern, Point3D { x: -1, y: 0, z: 0 }),
    (ShipDir::Starboard, Point3D { x: 0, y: 0, z: 1 }),
    (ShipDir::Port, Point3D { x: 0, y: 0, z: -1 }),
];

/// Swap the straight runs of the ship's rigging for chain, and the rest for bars on ships that
/// have them.
pub async fn chain_straights(ctx: &mut ShipCtx<'_>, dc: &DeckContext<'_>, state: &DeckState) {
    let place = dc.placement;
    let rig = &state.rigging;
    let editor = &*ctx.editor;
    let id_at = |c: Point3D| {
        let block = editor.get_cached_block(place.to_world(c));
        block.map(|b| b.id.as_str().to_string()).filter(|id| !id.ends_with(":air") && !id.ends_with(":water"))
    };

    // Which way a cell's chain would run: held at both ends, with no other line joining it.
    let straight = |c: Point3D| {
        AXES.into_iter().position(|a| {
            let ends = [c + a, c - a];
            let held = ends.iter().all(|e| rig.contains(e) || id_at(*e).is_some()) && ends.iter().any(|e| rig.contains(e));
            held && AXES.iter().filter(|b| **b != a).all(|&b| !rig.contains(&(c + b)) && !rig.contains(&(c - b)))
        })
    };
    let lines: HashMap<Point3D, usize> = rig.iter().filter_map(|&c| Some((c, straight(c)?))).collect();
    let run = |c: Point3D, axis: usize| {
        let along = |step: Point3D| {
            std::iter::successors(Some(c + step), |&n| Some(n + step)).take_while(|n| lines.get(n) == Some(&axis)).count()
        };
        1 + along(AXES[axis]) + along(Point3D::new(0, 0, 0) - AXES[axis])
    };
    let chains: HashMap<Point3D, usize> =
        lines.iter().filter(|(&c, &axis)| run(c, axis) >= MIN_CHAIN_RUN).map(|(&c, &axis)| (c, axis)).collect();

    let mut cells: Vec<Point3D> = rig.iter().copied().collect();
    cells.sort_by_key(|c| (c.y, c.x, c.z));
    let bars = dc.rigging == RiggingMaterial::BarsAndChain;
    let mut swaps: Vec<(Point3D, Block)> = Vec::new();
    for c in cells {
        if let Some(&axis) = chains.get(&c) {
            let along = match (axis, place.world_cardinal(ShipDir::Bow)) {
                (1, _) => "y",
                (0, Cardinal::East | Cardinal::West) | (2, Cardinal::North | Cardinal::South) => "x",
                _ => "z",
            };
            let state = std::collections::HashMap::from([("axis".to_string(), along.to_string())]);
            swaps.push((c, Block::new("minecraft:iron_chain".into(), Some(state), None)));
        } else if bars || LEVEL.iter().any(|(_, d)| chains.get(&(c + *d)).is_some_and(|&a| AXES[a] == *d || AXES[a] == Point3D::new(0, 0, 0) - *d)) {
            // Neither fence nor bars reach for a chain by themselves.
            let id = if bars { Some("minecraft:iron_bars".to_string()) } else { id_at(c) };
            let Some(id) = id else { continue };
            let joins = |d: Point3D| {
                let n = c + d;
                match chains.get(&n) {
                    Some(&a) => AXES[a] == d || AXES[a] == Point3D::new(0, 0, 0) - d,
                    None => rig.contains(&n) || id_at(n).is_some_and(|id| ["_fence", "_log", "_planks", "_wool"].iter().any(|s| id.ends_with(s))),
                }
            };
            let state = LEVEL.iter().map(|&(dir, d)| (place.world_cardinal(dir).to_string(), joins(d).to_string())).collect();
            swaps.push((c, Block::new(id.as_str().into(), Some(state), None)));
        }
    }
    for (c, block) in swaps {
        ctx.editor.place_block_forced(&block, place.to_world(c)).await;
    }
}

#[cfg(test)]
mod tests;

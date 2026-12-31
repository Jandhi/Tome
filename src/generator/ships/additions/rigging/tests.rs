//! Tests of the chain riggings: they only swap rigging, and every chain hangs between two things.

use super::super::super::{build_ship, Fitting, Fittings, HullShape, SailState, ShipOutput, ShipSpec};
use super::super::RiggingMaterial;
use super::*;
use crate::editor::{Editor, World};
use crate::generator::data::LoadedData;
use crate::generator::materials::PaletteId;
use crate::geometry::{Point2D, Rect3D};
use crate::noise::RNG;

async fn ship(data: &LoadedData, length: i32, seed: i64, rigging: RiggingMaterial) -> (Editor, ShipOutput) {
    let area = Rect3D::from_points(Point3D::new(0, 0, 0), Point3D::new(255, 127, 255));
    let mut editor = World::synthetic_water(area, 40, 64).get_offline_editor();
    let palette = data.palettes[&PaletteId::from("ship_oak")].clone();
    let mut rng = RNG::new(seed);
    let heading = [Cardinal::North, Cardinal::East, Cardinal::South, Cardinal::West][seed as usize % 4];
    let spec = ShipSpec::new(heading, length)
        .with_hull_shape(if seed % 2 == 0 { HullShape::Teardrop } else { HullShape::Oval })
        .with_sail_state(if seed % 3 == 0 { SailState::Furled } else { SailState::Full })
        .with_fittings(Fittings::only(&[Fitting::Shrouds]))
        .with_rigging(rigging);
    let mut ctx = ShipCtx::new(&mut editor, data, &palette, &mut rng);
    let ship = build_ship(&mut ctx, &spec, Point2D::new(128, 128)).await;
    (editor, ship)
}

/// The block at a ship-local cell, without its namespace, and its state `key`.
fn at(editor: &Editor, ship: &ShipOutput, c: Point3D, key: &str) -> (String, String) {
    let Some(b) = editor.get_cached_block(ship.placement.to_world(c)) else { return ("air".into(), String::new()) };
    let value = b.state.as_ref().and_then(|s| s.get(key)).cloned().unwrap_or_default();
    (b.id.as_str().replace("minecraft:", ""), value)
}

async fn check(length: i32) {
    let data = LoadedData::load().unwrap();
    for seed in 0..8 {
        let (fence, plain) = ship(&data, length, seed, RiggingMaterial::Fence).await;
        for rigging in [RiggingMaterial::FenceAndChain, RiggingMaterial::BarsAndChain] {
            let (editor, ship) = ship(&data, length, seed, rigging).await;
            let what = format!("length {length}, seed {seed}, {}", rigging.name());
            let id = |c: Point3D| at(&editor, &ship, c, "").0;
            let (mut level, mut upright, mut bars) = (0, 0, 0);
            for x in -10..length * 2 {
                for y in ship.weather_deck_y..=90 {
                    for z in -20..=20 {
                        let c = Point3D::new(x, y, z);
                        let (before, now) = (at(&fence, &plain, c, "").0, id(c));
                        if now == before {
                            continue;
                        }
                        assert!(before.ends_with("_fence"), "{what}: {now} in place of {before} at {c:?}");
                        if now == "iron_bars" {
                            assert_eq!(rigging, RiggingMaterial::BarsAndChain, "{what}: bars at {c:?}");
                            bars += 1;
                            continue;
                        }
                        assert_eq!(now, "iron_chain", "{what}: at {c:?}");
                        let axis = at(&editor, &ship, c, "axis").1;
                        let along_x = matches!(ship.placement.world_cardinal(ShipDir::Bow), Cardinal::East | Cardinal::West);
                        let step = match (axis.as_str(), along_x) {
                            ("y", _) => AXES[1],
                            ("x", true) | ("z", false) => AXES[0],
                            _ => AXES[2],
                        };
                        *(if axis == "y" { &mut upright } else { &mut level }) += 1;
                        for end in [c + step, c - step] {
                            assert_ne!(id(end), "air", "{what}: the {axis} chain at {c:?} ends in the air");
                        }
                        // Nothing hangs off the side of a chain.
                        for side in AXES.into_iter().filter(|a| *a != step) {
                            for n in [c + side, c - side] {
                                assert_ne!(id(n), "iron_bars", "{what}: a line leaves the chain at {c:?} sideways");
                            }
                        }
                    }
                }
            }
            assert_eq!(bars > 0, rigging == RiggingMaterial::BarsAndChain, "{what}");
            // Short ships carry no shrouds, and their stays may slope all the way.
            if length >= 32 {
                assert!(upright > 0, "{what}: no upright chain");
            }
            if length == 44 {
                assert!(level + upright >= 20, "{what}: only {level} level and {upright} upright");
            }
        }
    }
}

// One test per length, so they run side by side.
#[tokio::test]
async fn chain_rigging_at_length_26() {
    check(26).await;
}

#[tokio::test]
async fn chain_rigging_at_length_32() {
    check(32).await;
}

#[tokio::test]
async fn chain_rigging_at_length_44() {
    check(44).await;
}

/// 60 fence, 25 fence and chain, 15 bars and chain.
#[test]
fn rigging_shares() {
    let mut counts = [0; 3];
    for seed in 0..4000 {
        let pick = RiggingMaterial::pick(&mut RNG::new(seed));
        counts[RiggingMaterial::ALL.iter().position(|r| *r == pick).unwrap()] += 1;
    }
    let near = |n: i32, percent: i32| (n - percent * 40).abs() < 120;
    assert!(near(counts[0], 60) && near(counts[1], 25) && near(counts[2], 15), "{counts:?} of 4000");
}

//! Tests of the ship showcase: which ships it builds, and that they stand clear of each other.

use super::*;

#[test]
fn size_names_and_lengths_parse() {
    assert_eq!(ShipSize::parse("mixed").unwrap().lengths(), [14, 20, 26, 32, 38, 44]);
    assert_eq!(ShipSize::parse("small").unwrap().lengths(), [14, 20]);
    assert_eq!(ShipSize::parse("50").unwrap().lengths(), [50]);
    for tier in ["small", "medium", "large", "huge"] {
        let size = ShipSize::parse(tier).unwrap();
        assert!(!size.lengths().is_empty(), "{tier} covers no length");
        assert_eq!(size.tag(), tier);
    }
    for bad in ["13", "101", "-20", "enormous", ""] {
        assert!(ShipSize::parse(bad).is_err(), "{bad:?} should be refused");
    }
}

/// Every ship fits its own grid cell with water to spare, at the shortest, usual and longest
/// lengths: a ship reaching the edge would be cut off in its renders or run into the next.
#[tokio::test]
async fn ships_fit_their_cells() {
    for (size, count) in [(ShipSize::Length(14), 4), (ShipSize::Mixed, 12), (ShipSize::Length(100), 1)] {
        let fleet = build_fleet(Culture::Medieval, size, 7, count).await.unwrap();
        assert_eq!(fleet.ships.len(), count);
        let cell = cell_size(*size.lengths().last().unwrap());
        let cols = (count as f64).sqrt().ceil() as i32;
        for (i, s) in fleet.ships.iter().enumerate() {
            let (x, z) = (i as i32 % cols * cell.x, i as i32 / cols * cell.y);
            // The region already includes the CROP_PAD of water.
            let (lo, hi) = (s.region.min(), s.region.max());
            assert!(
                lo.x >= x && hi.x < x + cell.x && lo.z >= z && hi.z < z + cell.y,
                "ship {i} (length {}) at {lo:?}..{hi:?} leaves its cell at {x},{z} ({cell:?})", s.length,
            );
            assert!(hi.y < fleet.scene.bounds.max().y, "ship {i} reaches the top of the world");
            assert!(s.ship.on_water);
        }
    }
}

/// Ship `i` keeps its looks whatever the size, and the same options build the same scene.
#[tokio::test]
async fn looks_follow_the_seed_not_the_size() {
    let looks = |f: &Fleet| f.ships.iter().map(|s| (s.palette.clone(), s.ship.hull.shape, s.sails)).collect::<Vec<_>>();
    let small = build_fleet(Culture::Medieval, ShipSize::Length(20), 3, 6).await.unwrap();
    let again = build_fleet(Culture::Medieval, ShipSize::Length(20), 3, 6).await.unwrap();
    let large = build_fleet(Culture::Medieval, ShipSize::Length(38), 3, 6).await.unwrap();
    assert_eq!(looks(&small), looks(&large));
    let blocks = |f: &Fleet| f.scene.iter().map(|(p, b)| ((p.x, p.y, p.z), b.to_string())).collect::<std::collections::BTreeMap<_, _>>();
    assert!(blocks(&small) == blocks(&again), "the same options built different ships");
}

/// The sea is filled in around the hull but not inside it.
#[tokio::test]
async fn sea_surrounds_a_dry_hold() {
    let fleet = build_fleet(Culture::Medieval, ShipSize::Length(32), 5, 1).await.unwrap();
    let s = &fleet.ships[0];
    let beside = Point3D::new(s.region.min().x, WATER_Y - 1, s.region.min().z);
    assert_eq!(fleet.scene.block_id(beside), Some("minecraft:water"));
    let hold = s.ship.hull.interior.iter().map(|&c| s.ship.placement.to_world(c)).filter(|p| p.y < WATER_Y);
    let mut cells = 0;
    for p in hold {
        cells += 1;
        assert_ne!(fleet.scene.block_id(p), Some("minecraft:water"), "water in the hold at {p:?}");
    }
    assert!(cells > 0, "the hull should have cells below the waterline");
}

/// A ship is built only of its palette's woods (the lectern and furniture, which bring their
/// own, are not planks, trapdoors or fences), and all of them are used.
#[tokio::test]
async fn ships_are_built_of_their_palette() {
    let data = LoadedData::load().unwrap();
    for culture in [Culture::Medieval, Culture::Desert, Culture::Japanese] {
        let fleet = build_fleet(culture, ShipSize::Length(32), 11, 4).await.unwrap();
        for s in &fleet.ships {
            let id = data.ship_woods.palettes(culture).iter().find(|id| format!("{id:?}").contains(&s.palette)).unwrap();
            let palette = &data.palettes[id];
            let wood = |role| format!("{:?}", palette.get_material(role).unwrap());
            use crate::generator::materials::MaterialRole as R;
            let woods = [R::PrimaryWood, R::SecondaryWood, R::Accent, R::GroundFloor].map(wood);
            let mut seen = std::collections::BTreeSet::new();
            for (p, b) in fleet.scene.iter() {
                let (lo, hi) = (s.region.min(), s.region.max());
                if p.x < lo.x || p.x > hi.x || p.z < lo.z || p.z > hi.z { continue; }
                let block = b.to_string();
                let name = block.split('[').next().unwrap().trim_start_matches("minecraft:").to_string();
                if name.ends_with("_planks") { seen.insert(name); }
            }
            for name in &seen {
                assert!(woods.iter().any(|w| w.contains(&format!("\"{name}\""))), "{}: stray {name}, palette {woods:?}", s.palette);
            }
            // Decks are slabs and stairs above, but hold floors are planks, so every wood shows.
            for w in &woods {
                assert!(seen.iter().any(|n| w.contains(&format!("\"{n}\""))), "{}: {w} is never used ({seen:?})", s.palette);
            }
        }
    }
}

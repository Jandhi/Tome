//! Tests of the small fittings: where they fit, that they only touch what they may, and that
//! the deck stays usable.

use super::super::super::crew::crew_scenes;
use super::super::super::{build_ship, HullShape, SailState, ShipOutput, ShipSpec, Structures};
use super::super::DeckAddition;
use super::*;
use crate::editor::{Editor, World};
use crate::generator::data::LoadedData;
use crate::generator::materials::PaletteId;
use crate::geometry::{Cardinal, Point2D, Rect3D};
use crate::noise::RNG;

/// Desert wood, so awnings are spread.
const AWNING_WOOD: &str = "ship_acacia";

async fn ship(data: &LoadedData, wood: &str, length: i32, seed: i64, structures: Structures, fittings: Fittings) -> (Editor, ShipOutput) {
    let area = Rect3D::from_points(Point3D::new(0, 0, 0), Point3D::new(255, 127, 255));
    let mut editor = World::synthetic_water(area, 40, 64).get_offline_editor();
    let palette = data.palettes[&PaletteId::from(wood)].clone();
    let mut rng = RNG::new(seed);
    let heading = [Cardinal::North, Cardinal::East, Cardinal::South, Cardinal::West][seed as usize % 4];
    let spec = ShipSpec::new(heading, length)
        .with_hull_shape(if seed % 2 == 0 { HullShape::Teardrop } else { HullShape::Oval })
        .with_sail_state(if seed % 3 == 0 { SailState::Furled } else { SailState::Full })
        .with_structures(structures)
        .with_fittings(fittings);
    let mut ctx = ShipCtx::new(&mut editor, data, &palette, &mut rng);
    let ship = build_ship(&mut ctx, &spec, Point2D::new(128, 128)).await;
    (editor, ship)
}

fn id_at(editor: &Editor, ship: &ShipOutput, local: Point3D) -> String {
    editor.get_cached_block(ship.placement.to_world(local)).map_or("air".into(), |b| b.id.as_str().replace("minecraft:", ""))
}

/// What a fitting may stand in place of, by the block there on the ship without it.
fn may_replace(kind: Fitting, before: &str, is_port: bool) -> bool {
    let open = before == "air" || before == "water";
    let planks = before.ends_with("_planks");
    match kind {
        Fitting::Trim => planks || before.ends_with("_stairs"),
        // The cabins' furnishers hang things in an open port.
        Fitting::Windows => open || (is_port && !planks),
        // Cut into the ledges, and the gap in the rail with its posts.
        Fitting::Ladders => open || planks || before.ends_with("_stairs") || before.ends_with("_fence"),
        // Posts take the place of the rail.
        Fitting::Lanterns => open || before.ends_with("_fence"),
        Fitting::Figurehead => before == "air",
        _ => open,
    }
}

fn walkable(editor: &Editor, ship: &ShipOutput, x: i32, z: i32) -> bool {
    let id = |dy: i32| id_at(editor, ship, p(x, ship.weather_deck_y + dy, z));
    let passable = |b: String| b == "air" || b == "ladder" || b.ends_with("_door");
    id(0) != "air" && passable(id(1)) && passable(id(2))
}

fn reachable(editor: &Editor, ship: &ShipOutput, start: (i32, i32)) -> HashSet<(i32, i32)> {
    let mut seen: HashSet<(i32, i32)> = HashSet::from_iter([start]);
    let mut open = vec![start];
    while let Some((x, z)) = open.pop() {
        for next in [(x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)] {
            if walkable(editor, ship, next.0, next.1) && seen.insert(next) {
                open.push(next);
            }
        }
    }
    seen
}

/// Check one ship against the same ship without fittings.
fn check(data: &LoadedData, plain: &(Editor, ShipOutput), fitted: &(Editor, ShipOutput), what: &str) {
    let ((plain_editor, _), (editor, ship)) = (plain, fitted);
    let ports: HashSet<Point3D> = ship
        .fittings
        .iter()
        .filter(|f| f.kind == Fitting::Windows)
        .flat_map(|f| &f.cells)
        .filter(|&&c| id_at(editor, ship, c) == "glass_pane")
        .copied()
        .collect();
    let mut owner: std::collections::BTreeMap<(i32, i32, i32), Fitting> = Default::default();
    for f in &ship.fittings {
        for &c in &f.cells {
            let before = id_at(plain_editor, ship, c);
            if f.kind == Fitting::Windows {
                let after = id_at(editor, ship, c);
                assert!(after == "glass_pane" || after.ends_with("_trapdoor"), "{what}: {after} in the window at {c:?}");
            }
            assert!(may_replace(f.kind, &before, ports.contains(&c)), "{what}: {:?} replaces {before} at {c:?}", f.kind);
            if f.kind == Fitting::Trim {
                let form = |id: &str| id.rsplit('_').next().map(str::to_owned);
                assert_eq!(form(&id_at(editor, ship, c)), form(&before), "{what}: trim changes the shape at {c:?}");
            }
            if let Some(other) = owner.insert((c.x, c.y, c.z), f.kind) {
                assert_eq!(other, Fitting::Trim, "{what}: {:?} and {other:?} both at {c:?}", f.kind);
            }
        }
    }

    // Everything on deck that could be reached without the fittings still can.
    let helm = ship.helm_stand.map(|h| (h.x, h.z));
    let Some(start) = helm else { return };
    let deck = reachable(editor, ship, start);
    for s in &ship.structures {
        assert!(s.approach.iter().any(|c| deck.contains(c)), "{what}: the {:?} is cut off", s.kind);
    }
    let near = |x: i32, z: i32| (-1..=1).any(|dx| (-1..=1).any(|dz| deck.contains(&(x + dx, z + dz))));
    for h in ship.hatch_cells.iter().filter(|h| h.y == ship.weather_deck_y) {
        assert!(near(h.x, h.z), "{what}: the hatch at {h:?} is cut off");
    }
    if let Some(ladders) = ship.fittings.iter().find(|f| f.kind == Fitting::Ladders) {
        check_ladders(editor, ship, ladders, &deck, what);
    }
    let crew = crew_scenes(ship, &data.npc_data, &mut RNG::new(1));
    let covered: HashSet<(i32, i32)> = ship.fittings.iter().flat_map(|f| f.covered.iter().copied()).collect();
    let deck_cells = (0..ship.top_outline.len() as i32).flat_map(|x| (-20..=20).map(move |z| (x, z)));
    let bad: HashSet<Point3D> = deck_cells
        .filter(|c| covered.contains(c))
        .map(|(x, z)| ship.placement.to_world(p(x, ship.weather_deck_y + 1, z)))
        .collect();
    for scene in &crew {
        let at = scene.slots[0].pos;
        assert!(!bad.contains(&at), "{what}: a sailor stands on a fitting at {at:?}");
    }
}

/// Each ladder runs without a gap from the waterline to a rail opening that leads on deck,
/// against the hull all the way: a rung is over the last one or a block in from it, on
/// something to step onto. A climber's head stays clear.
fn check_ladders(editor: &Editor, ship: &ShipOutput, ladders: &BuiltFitting, deck: &HashSet<(i32, i32)>, what: &str) {
    for s in [1, -1] {
        let mut rungs: Vec<Point3D> =
            ladders.cells.iter().filter(|c| c.z * s > 0 && id_at(editor, ship, **c) == "ladder").copied().collect();
        rungs.sort_by_key(|c| c.y);
        let (low, high) = (rungs[0], *rungs.last().unwrap());
        assert_eq!((low.y, high.y), (ship.deck.deck_y, ship.weather_deck_y), "{what}: ladder ends");
        assert_eq!(rungs.len() as i32, high.y - low.y + 1, "{what}: a gap in the ladder");
        for pair in rungs.windows(2) {
            let step = (pair[0].z - pair[1].z) * s;
            assert!(step == 0 || step == 1, "{what}: the ladder cannot be climbed at {:?}", pair[1]);
        }
        let solid = |id: &str| id.ends_with("_planks") || id.ends_with("_stairs");
        for c in &rungs {
            let behind = id_at(editor, ship, *c - p(0, 0, s));
            assert!(solid(&behind), "{what}: {behind} behind the rung at {c:?}");
            for h in 1..=2 {
                let above = id_at(editor, ship, *c + p(0, h, 0));
                assert!(above == "air" || above == "ladder", "{what}: {above} over the rung at {c:?}");
            }
        }
        // Across the ledge and through the rail.
        let rail = ship.top_outline[high.x as usize];
        for z in rail - 1..high.z * s {
            assert!(walkable(editor, ship, high.x, s * z), "{what}: the way in is shut at z {}", s * z);
        }
        assert!(deck.contains(&(high.x, s * (rail - 1))), "{what}: the ladder leads nowhere");
    }
}

/// Each fitting alone and all together, bare and with every structure. Returns which fitted.
async fn check_length(length: i32, seeds: std::ops::Range<i64>) -> [bool; Fitting::ALL.len()] {
    let data = LoadedData::load().unwrap();
    let all = Structures::only(&[DeckAddition::Gallery, DeckAddition::Forecastle, DeckAddition::Cabin]);
    let mut fits = [false; Fitting::ALL.len()];
    for seed in seeds {
        for structures in [Structures::only(&[]), all.with_long(true, true).with_tall_gallery(true), all.with_long(false, false)] {
            let plain = ship(&data, AWNING_WOOD, length, seed, structures, Fittings::only(&[])).await;
            assert!(plain.1.fittings.is_empty());
            for kind in Fitting::ALL {
                let one = ship(&data, AWNING_WOOD, length, seed, structures, Fittings::only(&[kind])).await;
                assert!(one.1.fittings.iter().all(|f| f.kind == kind));
                fits[kind as usize] |= !one.1.fittings.is_empty();
                check(&data, &plain, &one, &format!("length {length}, seed {seed}, {structures:?}, {kind:?} alone"));
            }
            for (name, figure, _) in Figurehead::ALL {
                let wish = Fittings::only(&Fitting::ALL).with_figurehead(figure);
                let every = ship(&data, AWNING_WOOD, length, seed, structures, wish).await;
                check(&data, &plain, &every, &format!("length {length}, seed {seed}, {structures:?}, all with {name}"));
            }
        }
    }
    fits
}

fn names(fits: [bool; Fitting::ALL.len()]) -> Vec<&'static str> {
    Fitting::ALL.iter().filter(|k| fits[**k as usize]).map(|k| k.name()).collect()
}

// One test per length, so they run side by side.
#[tokio::test]
async fn small_ships_stay_plain() {
    assert!(names(check_length(14, 0..2).await).is_empty());
    assert!(names(check_length(20, 0..2).await).is_empty());
}

#[tokio::test]
async fn fittings_at_length_26() {
    assert_eq!(names(check_length(26, 0..6).await), ["trim", "figurehead", "windows", "lanterns"]);
}

#[tokio::test]
async fn fittings_at_length_32() {
    let fits = names(check_length(32, 0..6).await);
    for name in ["trim", "shrouds", "figurehead", "ladders", "windows", "lanterns"] {
        assert!(fits.contains(&name), "no {name} at length 32, only {fits:?}");
    }
    assert!(!fits.contains(&"boat"));
}

#[tokio::test]
async fn fittings_at_length_38() {
    let fits = names(check_length(38, 0..4).await);
    println!("{fits:?}");
    assert!(fits.len() >= 9, "only {fits:?} at length 38");
}

#[tokio::test]
async fn fittings_at_length_44() {
    let fits = names(check_length(44, 0..4).await);
    assert_eq!(fits.len(), Fitting::ALL.len(), "only {fits:?} at length 44");
}

/// Every figurehead is carved where the sides are high enough, clear of the water.
#[tokio::test]
async fn every_figurehead_fits_some_ship() {
    let data = LoadedData::load().unwrap();
    let bare = Structures::only(&[]);
    for (name, figure, _) in Figurehead::ALL {
        let mut carved = false;
        for seed in 0..12 {
            let wish = Fittings::only(&[Fitting::Figurehead]).with_figurehead(figure);
            let fitted = ship(&data, "ship_oak", 32, seed, bare, wish).await;
            if fitted.1.fittings.iter().any(|f| f.name == name) {
                let plain = ship(&data, "ship_oak", 32, seed, bare, Fittings::only(&[])).await;
                check(&data, &plain, &fitted, &format!("{name}, seed {seed}"));
                carved = true;
            }
        }
        assert!(carved, "no {name} on 12 ships");
    }
}

/// Rolled ships differ, and only cultures that spread awnings get one.
#[tokio::test]
async fn rolls_mix_fittings() {
    let data = LoadedData::load().unwrap();
    let mut mixes: HashSet<Vec<&str>> = HashSet::default();
    let mut counts = [0; Fitting::ALL.len()];
    for seed in 0..40 {
        let (_, ship) = ship(&data, "ship_oak", 44, seed, Structures::default(), Fittings::default()).await;
        let kinds: Vec<Fitting> = ship.fittings.iter().map(|f| f.kind).collect();
        assert!(!kinds.contains(&Fitting::Awning), "an awning on a medieval ship");
        assert!(!(kinds.contains(&Fitting::Capstan) && kinds.contains(&Fitting::Boat)), "a capstan and a boat");
        for k in kinds {
            counts[k as usize] += 1;
        }
        mixes.insert(ship.fittings.iter().map(|f| f.name).collect());
    }
    println!("{:?}", Fitting::ALL.map(|k| (k.name(), counts[k as usize])));
    assert!(mixes.len() >= 25, "only {} mixes in 40 ships", mixes.len());
    for k in Fitting::ALL.into_iter().filter(|&k| k != Fitting::Awning) {
        assert!((1..40).contains(&counts[k as usize]), "{} on {} of 40 ships", k.name(), counts[k as usize]);
    }
}

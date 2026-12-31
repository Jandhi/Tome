//! Tests of the deck structures: their minimum sizes, every combination, and that nothing
//! else on the ship runs into them.

use super::super::super::crew::crew_scenes;
use super::super::super::{build_ship, HullShape, SailState, ShipOutput, ShipSpec, Structures};
use super::super::SizeTier;
use super::*;
use crate::editor::{Editor, World};
use crate::generator::data::LoadedData;
use crate::generator::materials::PaletteId;
use crate::geometry::{Cardinal, Point2D, Rect3D};
use crate::noise::RNG;

const KINDS: [DeckAddition; 3] = [DeckAddition::Gallery, DeckAddition::Forecastle, DeckAddition::Cabin];

async fn ship(data: &LoadedData, length: i32, seed: i64, structures: Structures) -> (Editor, ShipOutput) {
    let area = Rect3D::from_points(Point3D::new(0, 0, 0), Point3D::new(255, 127, 255));
    let mut editor = World::synthetic_water(area, 40, 64).get_offline_editor();
    let palette = data.palettes[&PaletteId::from("ship_oak")].clone();
    let mut rng = RNG::new(seed);
    let heading = [Cardinal::North, Cardinal::East, Cardinal::South, Cardinal::West][seed as usize % 4];
    let spec = ShipSpec::new(heading, length)
        .with_hull_shape(if seed % 2 == 0 { HullShape::Teardrop } else { HullShape::Oval })
        .with_sail_state(if seed % 3 == 0 { SailState::Furled } else { SailState::Full })
        .with_structures(structures);
    let mut ctx = ShipCtx::new(&mut editor, data, &palette, &mut rng);
    let ship = build_ship(&mut ctx, &spec, Point2D::new(128, 128)).await;
    (editor, ship)
}

fn id_at(editor: &Editor, ship: &ShipOutput, local: Point3D) -> String {
    editor.get_cached_block(ship.placement.to_world(local)).map_or("air".into(), |b| b.id.as_str().replace("minecraft:", ""))
}

/// Whether someone can stand on the floor `y` at `(x, z)`.
fn walkable(editor: &Editor, ship: &ShipOutput, y: i32, x: i32, z: i32) -> bool {
    let id = |dy: i32| id_at(editor, ship, Point3D::new(x, y + dy, z));
    let passable = |b: String| b == "air" || b == "ladder" || b.ends_with("_door");
    id(0) != "air" && passable(id(1)) && passable(id(2))
}

/// Cells of the floor `y` that can be walked to from `start`.
fn reachable(editor: &Editor, ship: &ShipOutput, y: i32, start: (i32, i32)) -> HashSet<(i32, i32)> {
    let mut seen: HashSet<(i32, i32)> = HashSet::from_iter([start]);
    let mut open = vec![start];
    while let Some((x, z)) = open.pop() {
        for next in [(x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)] {
            if walkable(editor, ship, y, next.0, next.1) && seen.insert(next) {
                open.push(next);
            }
        }
    }
    seen
}

/// Every combination, over hulls and sails: each structure is the same whatever else is
/// built, nothing cuts through it, and its door, the helm, the hatches and the crew can all be
/// reached along the deck. `expect` says which of [`KINDS`] fit some ship of `length`.
async fn check_combinations(length: i32, long: bool, seeds: std::ops::Range<i64>, expect: [bool; 3]) {
    let data = LoadedData::load().unwrap();
    let mut built = [false; 3];
    for seed in seeds {
        let mut alone: [Option<Vec<Point3D>>; 3] = Default::default();
        for mask in [1usize, 2, 4, 3, 5, 6, 7] {
            let kinds: Vec<DeckAddition> = (0..3).filter(|i| mask & (1 << i) != 0).map(|i| KINDS[i]).collect();
            let (editor, ship) = ship(&data, length, seed, Structures::only(&kinds).with_long(long, long).with_tall_gallery(long)).await;
            let what = format!("length {length}, long {long}, seed {seed}, {kinds:?}");
            for (i, kind) in KINDS.iter().enumerate() {
                let cells = ship.structures.iter().find(|s| s.kind == *kind).map(|s| s.cells.clone());
                if mask == 1 << i {
                    built[i] |= cells.is_some();
                    alone[i] = cells;
                } else if long && *kind == DeckAddition::Cabin {
                    // It fits itself between the masts, which the long ones move.
                } else if kinds.contains(kind) {
                    assert_eq!(cells, alone[i], "{what}: {kind:?} differs from the one built alone");
                } else {
                    assert!(cells.is_none(), "{what}: {kind:?} was not asked for");
                }
            }
            check_clear(&editor, &ship, &what);
            check_reachable(&editor, &ship, &data, &what);
        }
    }
    assert_eq!(built, expect, "which of {KINDS:?} fit at length {length}");
}

// One test per length, so they run side by side.
#[tokio::test]
async fn combinations_at_length_32() {
    check_combinations(32, false, 0..4, [true, false, false]).await;
}

#[tokio::test]
async fn combinations_at_length_38() {
    check_combinations(38, false, 0..8, [true; 3]).await;
}

#[tokio::test]
async fn combinations_at_length_41() {
    check_combinations(41, false, 0..4, [true; 3]).await;
}

#[tokio::test]
async fn combinations_at_length_44() {
    check_combinations(44, false, 0..8, [true; 3]).await;
}

#[tokio::test]
async fn combinations_at_length_60() {
    check_combinations(60, false, 0..4, [true; 3]).await;
}

fn check_clear(editor: &Editor, ship: &ShipOutput, what: &str) {
    let deck = ship.weather_deck_y;
    for s in &ship.structures {
        let own: HashSet<Point3D> = s.cells.iter().copied().collect();
        let roof = deck + s.size.y;
        for &c in &s.cells {
            let id = id_at(editor, ship, c);
            let foreign = ["wool", "log", "chain", "quartz", "lectern", "trapdoor"];
            assert!(id != "air" && !foreign.iter().any(|f| id.contains(f)), "{what}: {id} in the {:?} at {c:?}", s.kind);
            // Fences only as rails, on top of everything but a lantern.
            let above = id_at(editor, ship, c + Point3D::new(0, 1, 0));
            let rail = s.tops.get(&(c.x, c.z)) == Some(&c.y) || above == "lantern";
            assert!(rail || !id.contains("fence"), "{what}: {id} in a wall of the {:?} at {c:?}", s.kind);
        }
        for &(x, z) in &s.covered {
            for y in deck + 1..roof {
                let c = Point3D::new(x, y, z);
                if !own.contains(&c) {
                    assert_eq!(id_at(editor, ship, c), "air", "{what}: something inside the {:?} at {c:?}", s.kind);
                }
            }
        }
        // Sails, booms and yards stay off the roof and its rail.
        for (&(x, z), &top) in &s.tops {
            let c = Point3D::new(x, top + 1, z);
            assert_eq!(id_at(editor, ship, c), "air", "{what}: something rests on the {:?} at {c:?}", s.kind);
        }
    }
}

fn check_reachable(editor: &Editor, ship: &ShipOutput, data: &LoadedData, what: &str) {
    let helm = ship.helm_stand.unwrap_or_else(|| panic!("{what}: no helm"));
    let deck = reachable(editor, ship, ship.weather_deck_y, (helm.x, helm.z));
    for s in &ship.structures {
        assert!(deck.contains(&(s.door.x, s.door.z)), "{what}: the door of the {:?} is out of reach", s.kind);
        for cell in &s.approach {
            assert!(deck.contains(cell), "{what}: {cell:?} in front of the {:?} is out of reach", s.kind);
        }
    }
    for s in &ship.structures {
        let Some(up) = s.upper_door else { continue };
        // From the top of the ladder, over the lower roof.
        let ladder = Point3D::new(s.door.x, s.door.y + 2, 1);
        let roof = reachable(editor, ship, ladder.y, (ladder.x, ladder.z));
        assert!(roof.contains(&(up.x, up.z)), "{what}: the upper door of the {:?} is out of reach", s.kind);
    }
    let hatches: Vec<_> = ship.hatch_cells.iter().filter(|c| c.y == ship.weather_deck_y).collect();
    assert!(!hatches.is_empty(), "{what}: no way below deck");
    for c in hatches {
        assert!(deck.contains(&(c.x, c.z)), "{what}: the hatch at {c:?} is out of reach");
    }
    let posts: HashSet<Point3D> =
        crew_scenes(ship, &data.npc_data, &mut RNG::new(1)).iter().map(|s| s.slots[0].pos).collect();
    let on_deck = |&(x, z): &(i32, i32)| ship.placement.to_world(Point3D::new(x, ship.weather_deck_y + 1, z));
    let open: HashSet<Point3D> =
        deck.iter().filter(|(x, z)| !is_taken(&ship.structures, *x, *z)).map(on_deck).collect();
    for p in &posts {
        assert!(open.contains(p), "{what}: a crew member at {p:?} is not on open deck");
    }
}

#[tokio::test]
async fn long_combinations_at_length_38() {
    check_combinations(38, true, 0..6, [true; 3]).await;
}

#[tokio::test]
async fn long_combinations_at_length_44() {
    check_combinations(44, true, 0..6, [true; 3]).await;
}

#[tokio::test]
async fn long_combinations_at_length_60() {
    check_combinations(60, true, 0..3, [true; 3]).await;
}

/// The long versions are longer than the usual ones, and too short a ship never gets them.
#[tokio::test]
async fn long_versions_are_longer() {
    let data = LoadedData::load().unwrap();
    let kinds = [DeckAddition::Gallery, DeckAddition::Forecastle];
    for length in [32, 38, 44, 60] {
        let mut sizes = Vec::new();
        for long in [false, true] {
            let (_, ship) = ship(&data, length, 1, Structures::only(&kinds).with_long(long, long)).await;
            sizes.push(ship.structures.iter().map(|s| s.size.x).collect::<Vec<_>>());
        }
        if length < 38 {
            assert_eq!(sizes[0], sizes[1], "length {length}");
        } else {
            assert_eq!(sizes[0].len(), 2, "length {length}");
            assert!((0..2).all(|i| sizes[1][i] >= sizes[0][i] + 3), "length {length}: usual {:?}, long {:?}", sizes[0], sizes[1]);
        }
    }
}

/// A second storey is only built where it has room: on the long galleries, not the usual ones.
#[tokio::test]
async fn second_storey_needs_room() {
    let data = LoadedData::load().unwrap();
    for (length, long, fits) in [(32, true, false), (38, false, false), (38, true, true), (44, false, false), (44, true, true)] {
        for seed in 0..2 {
            let wish = Structures::only(&[DeckAddition::Gallery]).with_long(long, false).with_tall_gallery(true);
            let (_, ship) = ship(&data, length, seed, wish).await;
            assert_eq!(ship.structures[0].upper_door.is_some(), fits, "length {length}, long {long}");
        }
    }
}

/// Below its minimum a structure is never built, even when forced, and none is ever smaller.
#[tokio::test]
async fn minimum_sizes_hold() {
    use super::super::super::tuning::*;
    let data = LoadedData::load().unwrap();
    for length in [14, 20, 26, 30, 31, 32, 35, 37, 38, 41, 44] {
        for seed in 0..4 {
            let (_, ship) = ship(&data, length, seed, Structures::only(&KINDS)).await;
            for s in &ship.structures {
                let (min_ship, min_length, min_width) = match s.kind {
                    DeckAddition::Gallery => (GALLERY_MIN_SHIP, *GALLERY_LENGTHS.start(), 5),
                    DeckAddition::Forecastle => (FORECASTLE_MIN_SHIP, FORECASTLE_MIN_LENGTH, FORECASTLE_MIN_WIDTH),
                    _ => (DECKHOUSE_MIN_SHIP, *DECKHOUSE_LENGTHS.start(), 2 * DECKHOUSE_HALF_WIDTHS.start() + 1),
                };
                if s.kind == DeckAddition::Gallery && s.upper_door.is_none() {
                    let tiers = if length >= GALLERY_TWO_TIER_SHIP { 2 } else { 1 };
                    assert_eq!(s.size.y, 2 + tiers, "gallery height on length {length}");
                }
                assert!(length >= min_ship, "a {:?} on a ship of length {length}", s.kind);
                assert!(s.size.x >= min_length && s.size.z >= min_width, "{:?} of {:?} on length {length}", s.kind, s.size);
            }
        }
    }
}

/// Rolled, the gallery is the most common, then the forecastle, then the deckhouse, and few
/// ships have all three; small ships have none.
#[test]
fn rolls_mix_structures() {
    let roll = |tier: SizeTier| {
        let (mut counts, mut all, mut none) = ([0; 3], 0, 0);
        for seed in 0..1000 {
            let rng = RNG::new(seed).fork("structures");
            let got = KINDS.map(|k| Structures::default().wants(k, tier, &rng));
            (0..3).for_each(|i| counts[i] += got[i] as i32);
            all += (got == [true; 3]) as i32;
            none += (got == [false; 3]) as i32;
        }
        (counts, all, none)
    };
    for tier in [SizeTier::Large, SizeTier::Huge] {
        let ([gallery, forecastle, deckhouse], all, none) = roll(tier);
        assert!(gallery > forecastle && forecastle > deckhouse && deckhouse > 100, "{tier:?}: {gallery}/{forecastle}/{deckhouse}");
        assert!(all > 0 && all < 200 && none > 50, "{tier:?}: {all} with all three, {none} with none");
    }
    assert_eq!(roll(SizeTier::Medium).0, [0; 3]);
}

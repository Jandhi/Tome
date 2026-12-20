use super::*;
use crate::geometry::{Cardinal, Point2D};
use crate::generator::buildings_v2::walls::{Opening, WallSegment, WindowStyle};

/// A straight wall along x with one window, and its shell: every cell of
/// its four rows, minus the window.
fn wall(len: i32, window_width: u32) -> (WallSegments, Vec<Point3D>) {
    let window = Opening { kind: OpeningKind::Window(WindowStyle::Wide), offset: 2, width: window_width, height: 2, y_offset: 1 };
    let seg = WallSegment {
        start: Point2D::new(0, 0),
        end: Point2D::new(len - 1, 0),
        extra_start: None,
        extra_end: None,
        facing: Cardinal::South,
        floor: 0,
        base_y: 64,
        height: 4,
        knee: 0,
        length: len,
        openings: vec![window],
        paper: false,
    };
    let shell = (0..len)
        .flat_map(|x| (0..4).map(move |r| (x, r)))
        .filter(|&(x, r)| !(x >= 2 && x < 2 + window_width as i32 && (1..3).contains(&r)))
        .map(|(x, r)| Point3D::new(x, 64 + r, 0))
        .collect();
    (WallSegments { segments: vec![seg] }, shell)
}

#[test]
fn ramp_index_spreads_levels_over_any_ramp() {
    assert_eq!((0..4).map(|l| ramp_index(l, 4)).collect::<Vec<_>>(), [0, 1, 2, 3]);
    assert_eq!((0..4).map(|l| ramp_index(l, 3)).collect::<Vec<_>>(), [0, 1, 2, 2]);
    assert_eq!((0..4).map(|l| ramp_index(l, 2)).collect::<Vec<_>>(), [0, 0, 1, 1]);
    assert_eq!((0..4).map(|l| ramp_index(l, 1)).collect::<Vec<_>>(), [0, 0, 0, 0]);
    assert_eq!((0..4).map(|l| moisture_index(l, 2)).collect::<Vec<_>>(), [0, 1, 1, 1]);
}

#[test]
fn none_leaves_walls_clean() {
    let (walls, shell) = wall(12, 2);
    let field = WeatherField::new(Weathering::None, 7, 64, -0.2);
    let (wear, wet, dry, _) = field.levels(&shell, &Boosts::from_walls(&walls, 7), &|_| 0.0);
    for l in [wear, wet, dry] {
        assert_eq!(l.stats().levels[0] as usize, l.cells.len());
    }
}

#[test]
fn heavy_walls_have_no_skips_or_lone_cells() {
    let mut total = [0u32; LEVELS as usize];
    for seed in 0..300u32 {
        let (walls, shell) = wall(5 + (seed % 14) as i32, 1 + seed % 2);
        for level in [Weathering::Light, Weathering::Heavy] {
            let field = WeatherField::new(level, seed, 64, 0.0);
            let (wear, wet, dry, _) = field.levels(&shell, &Boosts::from_walls(&walls, seed), &|_| 0.0);
            for s in [wear.stats(), wet.stats(), dry.stats()] {
                assert_eq!(s.skips, 0, "seed {seed} {level:?}: {s:?}");
                assert_eq!(s.isolated, 0, "seed {seed} {level:?}: {s:?}");
            }
            let s = wear.stats();
            for k in 0..LEVELS as usize {
                total[k] += s.levels[k];
            }
        }
    }
    // Clean stays the majority and each deeper level is rarer.
    let [a, b, c, d] = total;
    assert!(a > b && b > c && c >= d && c > 0, "{total:?}");
}

#[test]
fn windows_raise_the_cells_under_them() {
    // Averaged over many seeds, the cell under a sill scores higher than
    // the same row away from any window.
    let (mut under, mut away) = (0.0f32, 0.0f32);
    for seed in 0..200u32 {
        let (walls, shell) = wall(16, 1);
        let (_, _, _, scores) = WeatherField::new(Weathering::Heavy, seed, 64, 0.0).levels(&shell, &Boosts::from_walls(&walls, seed), &|_| 0.0);
        let at = |x: i32| scores.iter().find(|c| c.pos.x == x && c.pos.y == 64).unwrap().wear;
        under += at(2);
        away += at(10);
    }
    assert!(under > away + 0.1 * 200.0, "under {under} vs away {away}");
}

#[test]
fn drying_rises_towards_the_top() {
    // Averaged over many seeds, the wall's top row is drier than its
    // bottom row (damp at the base, height and sky at the top).
    let (mut top, mut bottom) = (0.0f32, 0.0f32);
    for seed in 0..200u32 {
        let (walls, shell) = wall(16, 1);
        let (_, _, _, scores) = WeatherField::new(Weathering::Heavy, seed, 64, 0.0).levels(&shell, &Boosts::from_walls(&walls, seed), &|_| 0.0);
        let row = |y: i32| scores.iter().filter(|c| c.pos.y == y).map(|c| c.wet).sum::<f32>();
        top += row(67);
        bottom += row(64);
    }
    assert!(top < bottom, "top {top} vs bottom {bottom}");
}

#[test]
fn climate_moves_wet_and_dry_but_not_wear() {
    // The same walls in an arid and a tropical biome: identical wear,
    // more dry cells in the arid one, more wet cells in the tropical one.
    let count = |base: f32| {
        let (mut wear, mut wet, mut dry) = ([0u32; LEVELS as usize], 0u32, 0u32);
        for seed in 0..200u32 {
            let (walls, shell) = wall(16, 1);
            let (w, m, d, _) = WeatherField::new(Weathering::Heavy, seed, 64, base).levels(&shell, &Boosts::from_walls(&walls, seed), &|_| 0.0);
            let (ws, ms, ds) = (w.stats(), m.stats(), d.stats());
            for k in 0..LEVELS as usize {
                wear[k] += ws.levels[k];
            }
            wet += ms.levels[1..].iter().sum::<u32>();
            dry += ds.levels[1..].iter().sum::<u32>();
        }
        (wear, wet, dry)
    };
    let (arid_wear, arid_wet, arid_dry) = count(-0.2);
    let (trop_wear, trop_wet, trop_dry) = count(0.15);
    assert_eq!(arid_wear, trop_wear);
    assert!(arid_dry > trop_dry && trop_wet > arid_wet, "arid wet {arid_wet} dry {arid_dry}; tropical wet {trop_wet} dry {trop_dry}");
}

#[test]
fn water_nearby_wets_and_fades() {
    assert!((water_wetness(0) - WATER_WET).abs() < 1e-6);
    assert!(water_wetness(4) > water_wetness(12));
    assert_eq!(water_wetness(WATER_RANGE as u16), 0.0);
    assert_eq!(water_wetness(200), 0.0);
    // The same walls by a river come out wetter than inland, wear unchanged.
    let (mut inland, mut river) = (0u32, 0u32);
    for seed in 0..200u32 {
        let (walls, shell) = wall(16, 1);
        let field = WeatherField::new(Weathering::Heavy, seed, 64, 0.0);
        let boosts = Boosts::from_walls(&walls, seed);
        let (w0, m0, _, _) = field.levels(&shell, &boosts, &|_| 0.0);
        let (w1, m1, _, _) = field.levels(&shell, &boosts, &|_| water_wetness(2));
        assert_eq!(w0.stats().levels, w1.stats().levels);
        inland += m0.stats().levels[1..].iter().sum::<u32>();
        river += m1.stats().levels[1..].iter().sum::<u32>();
    }
    assert!(river > inland, "river {river} vs inland {inland}");
}

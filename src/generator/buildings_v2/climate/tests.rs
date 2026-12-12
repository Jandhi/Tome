use super::*;

fn biome(name: &str) -> Biome {
    Biome::from(name)
}

/// A uniform biome map of one biome name.
fn uniform(name: &str, n: usize) -> Vec<Vec<Biome>> {
    vec![vec![biome(name); n]; n]
}

/// A square map that is `cherry_frac` of `signal` biome (top rows) and the
/// rest `base` — models a build area straddling a grove.
fn mixed(base: &str, signal: &str, signal_frac: f32, n: usize) -> Vec<Vec<Biome>> {
    let signal_cols = (n as f32 * signal_frac).round() as usize;
    let mut map = vec![vec![biome(base); n]; n];
    for (i, col) in map.iter_mut().enumerate() {
        if i < signal_cols {
            for cell in col.iter_mut() {
                *cell = biome(signal);
            }
        }
    }
    map
}

#[test]
fn climate_buckets_cover_the_key_biomes() {
    assert_eq!(Climate::from_biome(&biome("desert")), Climate::Arid);
    assert_eq!(Climate::from_biome(&biome("savanna")), Climate::Arid);
    assert_eq!(Climate::from_biome(&biome("jungle")), Climate::Tropical);
    assert_eq!(Climate::from_biome(&biome("mangrove_swamp")), Climate::Tropical);
    assert_eq!(Climate::from_biome(&biome("bamboo_jungle")), Climate::Bamboo);
    assert_eq!(Climate::from_biome(&biome("cherry_grove")), Climate::Cherry);
    assert_eq!(Climate::from_biome(&biome("snowy_taiga")), Climate::Boreal);
    assert_eq!(Climate::from_biome(&biome("plains")), Climate::Temperate);
    assert_eq!(Climate::from_biome(&biome("forest")), Climate::Temperate);
    assert_eq!(Climate::from_biome(&biome("ocean")), Climate::Water);
    assert_eq!(Climate::from_biome(&biome("river")), Climate::Water);
    assert_eq!(Climate::from_biome(&biome("frozen_river")), Climate::Water);
    // Beaches are land: they vote.
    assert_eq!(Climate::from_biome(&biome("beach")), Climate::Temperate);
    // Unknown / unmatched falls through to temperate.
    assert_eq!(Climate::from_biome(&Biome::unknown()), Climate::Temperate);
}

/// Water carries no culture weight: a jungle island in a sea of ocean cells
/// resolves Japanese every time (the ocean must not dilute it toward
/// Medieval), and an all-water map falls back to Medieval.
#[test]
fn water_does_not_dilute_the_land_vote() {
    // 20% jungle, 80% ocean — pre-fix the ocean out-voted the jungle 4:1.
    let map = mixed("ocean", "jungle", 0.20, 10);
    for seed in 0..50i64 {
        let mut rng = RNG::new(seed);
        assert_eq!(select_culture(&map, &mut rng), Culture::Japanese);
        assert_eq!(select_culture(&uniform("ocean", 8), &mut rng), Culture::Medieval);
    }
}

/// Pure single-climate build areas resolve deterministically: arid → Desert,
/// tropical/cherry/bamboo → Japanese, temperate/boreal → Medieval.
#[test]
fn pure_climates_resolve_deterministically() {
    for seed in 0..50i64 {
        let mut rng = RNG::new(seed);
        assert_eq!(select_culture(&uniform("desert", 8), &mut rng), Culture::Desert);
        assert_eq!(select_culture(&uniform("jungle", 8), &mut rng), Culture::Japanese);
        assert_eq!(select_culture(&uniform("cherry_grove", 8), &mut rng), Culture::Japanese);
        assert_eq!(select_culture(&uniform("bamboo_jungle", 8), &mut rng), Culture::Japanese);
        assert_eq!(select_culture(&uniform("plains", 8), &mut rng), Culture::Medieval);
        assert_eq!(select_culture(&uniform("forest", 8), &mut rng), Culture::Medieval);
        assert_eq!(select_culture(&uniform("snowy_taiga", 8), &mut rng), Culture::Medieval);
    }
}

/// A modest bamboo stand inside an otherwise temperate build area flips the
/// town Japanese a clear majority of the time, because it is weighted
/// `JAPANESE_SIGNAL_WEIGHT`× a plain cell. With ~20% bamboo the Japanese
/// weight (0.20·10 = 2.0) dwarfs the Medieval weight (0.80).
#[test]
fn bamboo_stand_flips_temperate_town() {
    let map = mixed("plains", "bamboo_jungle", 0.20, 10);
    let mut jap = 0;
    const N: i64 = 2000;
    for seed in 0..N {
        let mut rng = RNG::new(seed);
        if select_culture(&map, &mut rng) == Culture::Japanese {
            jap += 1;
        }
    }
    let frac = jap as f32 / N as f32;
    assert!(frac > 0.65, "bamboo_jungle: only {frac:.2} of towns went Japanese");
}

/// Live analysis (needs a running server): for each named candidate area, set
/// the build area, load the world's biome map, and report the climate/culture
/// breakdown the generator would see — biome tallies, summed culture weights,
/// draw probabilities, and the actual pick across seeds 0..20 using the same
/// RNG keying as `generate_settlement` (`from_seed_and_string("culture_select")`).
/// Pure analysis: nothing is placed; the original build area is restored.
/// Run with `cargo test analyze_candidate_area_cultures -- --nocapture`.
#[tokio::test]
async fn analyze_candidate_area_cultures() {
    use crate::editor::World;
    use crate::http_mod::GDMCHTTPProvider;
    use crate::noise::Seed;

    let areas: [(&str, (i32, i32), (i32, i32)); 4] = [
        ("Sunflower Plains & Cherry Hill", (3000, 10800), (4000, 11800)),
        ("Swamp Lake", (0, 400), (800, 1200)),
        ("The Caldera", (3800, 3200), (4200, 3500)),
        ("Savanna Valley", (4000, 2800), (4800, 3600)),
    ];

    let provider = GDMCHTTPProvider::new();
    let original = provider.get_build_area().await.ok();

    for (name, (x1, z1), (x2, z2)) in areas {
        provider
            .command(vec![format!("buildarea set {x1} -60 {z1} {x2} 200 {z2}")])
            .await
            .expect("failed to set build area");
        let world = World::new(&provider)
            .await
            .expect("failed to load world for area");

        let biome_map = world.get_ground_biome_map();
        let mut biome_counts: crate::util::HashMap<&str, usize> =
            crate::util::HashMap::default();
        let (mut med, mut jap, mut des) = (0.0f64, 0.0f64, 0.0f64);
        let mut cells = 0usize;
        for column in biome_map {
            for biome in column {
                *biome_counts.entry(biome.name()).or_default() += 1;
                let (m, j, d) = Climate::from_biome(biome).culture_weights();
                med += m as f64;
                jap += j as f64;
                des += d as f64;
                cells += 1;
            }
        }
        let total = med + jap + des;

        println!("\n=== {name} ({x1},{z1}) → ({x2},{z2}), {cells} cells ===");
        let mut sorted: Vec<_> = biome_counts.into_iter().collect();
        sorted.sort_by(|a, b| b.1.cmp(&a.1));
        for (biome, count) in &sorted {
            let climate = Climate::from_biome(&Biome::from(*biome));
            println!(
                "  {:>6.2}% {:<40} {:?}",
                100.0 * *count as f64 / cells as f64,
                biome,
                climate
            );
        }
        println!(
            "  weights: Medieval {:.0} ({:.1}%) | Japanese {:.0} ({:.1}%) | Desert {:.0} ({:.1}%)",
            med, 100.0 * med / total,
            jap, 100.0 * jap / total,
            des, 100.0 * des / total,
        );

        let picks: Vec<String> = (0..20i64)
            .map(|seed| {
                let mut rng = RNG::from_seed_and_string(Seed(seed), "culture_select");
                format!("{:?}", select_culture(biome_map, &mut rng))
            })
            .collect();
        println!("  picks for seeds 0..20: {}", picks.join(", "));
    }

    if let Some(area) = original {
        let (o, m) = (area.origin, area.max());
        provider
            .command(vec![format!(
                "buildarea set {} {} {} {} {} {}",
                o.x, o.y, o.z, m.x, m.y, m.z
            )])
            .await
            .expect("failed to restore original build area");
    }
}

/// Cherry is a hard override: any cherry cell — even a single one in a sea of
/// plains — forces the town Japanese on every seed. A build area containing a
/// cherry grove was chosen for it; losing the draw would read as a bug.
#[test]
fn any_cherry_cell_forces_japanese() {
    let mut sliver = uniform("plains", 10);
    for z in 0..3 {
        sliver[9][z] = biome("cherry_grove"); // 3 cells in a corner
    }
    let mut lone = uniform("plains", 10);
    lone[7][4] = biome("cherry_grove"); // one cell
    for seed in 0..50i64 {
        let mut rng = RNG::new(seed);
        assert_eq!(select_culture(&sliver, &mut rng), Culture::Japanese);
        assert_eq!(select_culture(&lone, &mut rng), Culture::Japanese);
    }
}

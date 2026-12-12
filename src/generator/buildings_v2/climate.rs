//! Build-area climate → settlement culture selection.
//!
//! A settlement adopts one [`Culture`], chosen from the build area's biome map so
//! the town fits its surroundings. The mapping:
//!
//! - **Arid** (desert, savanna, badlands) → Desert.
//! - **Tropical** (jungle, swamp, mangrove, lush) → Japanese.
//! - **Cherry grove** → Japanese, *forced*: any cherry cell in the build area
//!   makes the town Japanese outright. It's the iconic Japanese landmark, and a
//!   build area was almost certainly chosen around it on purpose — losing the
//!   draw to surrounding plains reads as a bug, not variety.
//! - **Bamboo jungle** → Japanese, weighted heavier ([`JAPANESE_SIGNAL_WEIGHT`])
//!   than an ordinary cell but still a weight, not an override.
//! - **Water** (oceans, rivers) → no vote. Water says nothing about what culture
//!   fits the land, so a river-wrapped or coastal build area is judged by its
//!   actual terrain instead of being diluted toward the default.
//! - Everything else — temperate forest/plains and cold/boreal — → Medieval (the
//!   default), plus unknown.
//!
//! Selection sums a per-cell culture weight over the whole biome map and makes one
//! weighted random draw, so a build area straddling biomes leans toward its
//! dominant climate but can still surface a minority culture — and a heavy cherry/
//! bamboo cell outweighs many plain ones.

use crate::minecraft::Biome;
use crate::noise::RNG;

use super::Culture;

/// Per-cell Japanese weight for a bamboo jungle cell. Set well above 1 so a
/// comparatively small stand in the build area dominates the summed weights and
/// flips the town Japanese, while staying a weight (not a hard override) so a
/// lone stray cell among a sea of plains doesn't necessarily decide it. Cherry
/// groves go further: any cherry cell forces Japanese outright (see
/// [`select_culture`]).
const JAPANESE_SIGNAL_WEIGHT: f32 = 10.0;

/// Coarse climate class of one biome cell — the axis culture cares about
/// (temperature + humidity), distinct from the wood/stone biome buckets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Climate {
    /// Hot + dry: desert, savanna, badlands → Desert.
    Arid,
    /// Warm + wet: jungle, swamp, mangrove, lush → Japanese (ordinary weight).
    Tropical,
    /// Bamboo jungle → Japanese, weighted heavily ([`JAPANESE_SIGNAL_WEIGHT`]).
    Bamboo,
    /// Cherry grove → Japanese, forced: any cherry cell decides the culture.
    Cherry,
    /// Cold: taiga, snowy, frozen, peaks → Medieval.
    Boreal,
    /// Open water: oceans and rivers. No culture vote — water doesn't say what
    /// culture fits the land, so it shouldn't dilute coastal/river build areas
    /// toward the Medieval default.
    Water,
    /// The temperate middle (plains, forest, birch, dark-forest, meadow) → the
    /// Medieval default. Also the catch-all for unknown biomes.
    Temperate,
}

impl Climate {
    /// Classify a biome. Arid / Tropical / Bamboo / Cherry / Boreal are matched
    /// explicitly; everything else (incl. unknown, ocean, river) is Temperate.
    pub fn from_biome(biome: &Biome) -> Climate {
        use Climate::*;
        match biome.name() {
            // Hot + dry.
            "desert" | "desert_hills" | "desert_lakes"
            | "savanna" | "savanna_plateau" | "shattered_savanna"
            | "shattered_savanna_plateau" | "windswept_savanna"
            | "badlands" | "badlands_plateau" | "wooded_badlands"
            | "wooded_badlands_plateau" | "modified_badlands_plateau"
            | "modified_wooded_badlands_plateau" | "eroded_badlands" => Arid,

            // Bamboo — heavy Japanese signal.
            "bamboo_jungle" | "bamboo_jungle_hills" => Bamboo,

            // Cherry — heavy Japanese signal.
            "cherry_grove" => Cherry,

            // Other warm + wet → ordinary Japanese.
            "jungle" | "jungle_hills" | "jungle_edge" | "modified_jungle"
            | "modified_jungle_edge" | "sparse_jungle" | "swamp" | "swamp_hills"
            | "mangrove_swamp" | "lush_caves" => Tropical,

            // Cold.
            "taiga" | "taiga_hills" | "taiga_mountains" | "snowy_taiga"
            | "snowy_taiga_hills" | "snowy_taiga_mountains" | "giant_tree_taiga"
            | "giant_tree_taiga_hills" | "giant_spruce_taiga"
            | "giant_spruce_taiga_hills" | "old_growth_pine_taiga"
            | "old_growth_spruce_taiga" | "snowy_tundra" | "snowy_plains"
            | "snowy_mountains" | "snowy_forest" | "snowy_slopes" | "snowy_beach"
            | "grove" | "frozen_peaks" | "jagged_peaks" | "stony_peaks"
            | "ice_spikes" => Boreal,

            // Open water — no culture vote.
            "ocean" | "deep_ocean" | "cold_ocean" | "deep_cold_ocean"
            | "frozen_ocean" | "deep_frozen_ocean" | "lukewarm_ocean"
            | "deep_lukewarm_ocean" | "warm_ocean" | "river" | "frozen_river" => Water,

            // Plains, forests, meadows, beaches, unknown → temperate.
            _ => Temperate,
        }
    }

    /// How wet a house in this climate starts, for weathering (the signed
    /// wetness score's base): arid houses start dry, so they bleach more and
    /// grow moss less; tropical ones start damp. Wear doesn't depend on it.
    pub fn base_wetness(self) -> f32 {
        match self {
            Climate::Arid => -0.2,
            Climate::Temperate => 0.0,
            Climate::Boreal => 0.05,
            Climate::Water => 0.1,
            Climate::Tropical | Climate::Bamboo | Climate::Cherry => 0.15,
        }
    }

    /// Per-cell culture weights `(medieval, japanese, desert)`. Arid → Desert,
    /// tropical/bamboo → Japanese (bamboo heavy), water → no vote, everything
    /// else → Medieval. Cherry never reaches the draw — [`select_culture`]
    /// short-circuits on it — but weighs in like bamboo for completeness.
    fn culture_weights(self) -> (f32, f32, f32) {
        match self {
            Climate::Arid => (0.0, 0.0, 1.0),
            Climate::Tropical => (0.0, 1.0, 0.0),
            Climate::Bamboo | Climate::Cherry => (0.0, JAPANESE_SIGNAL_WEIGHT, 0.0),
            Climate::Water => (0.0, 0.0, 0.0),
            Climate::Boreal | Climate::Temperate => (1.0, 0.0, 0.0),
        }
    }
}

/// Pick a settlement culture from the build area's biome map. A cherry grove
/// anywhere in the area forces Japanese outright — it's the iconic landmark and
/// the build area was almost certainly chosen around it. Otherwise sums per-cell
/// culture weights over every cell and makes one weighted random draw on `rng`,
/// so the choice fits the dominant climate yet a straddling area can surface a
/// minority culture — and a bamboo stand, weighted heavily, pulls the town
/// Japanese even when it's a minority of the build area. Water cells carry no
/// weight, so coastal/river areas are judged by their land. Deterministic in
/// `rng`; an empty or all-water map (or the synthetic offline world's all-unknown
/// one) falls back to Medieval.
pub fn select_culture(biome_map: &[Vec<Biome>], rng: &mut RNG) -> Culture {
    let (mut med, mut jap, mut des) = (0.0f32, 0.0f32, 0.0f32);
    for column in biome_map {
        for biome in column {
            let climate = Climate::from_biome(biome);
            if climate == Climate::Cherry {
                return Culture::Japanese;
            }
            let (m, j, d) = climate.culture_weights();
            med += m;
            jap += j;
            des += d;
        }
    }

    if med + jap + des <= 0.0 {
        return Culture::Medieval;
    }

    let weights = vec![
        (Culture::Medieval, med),
        (Culture::Japanese, jap),
        (Culture::Desert, des),
    ];
    *rng.choose_weighted_vec(&weights)
}

#[cfg(test)]
mod tests;

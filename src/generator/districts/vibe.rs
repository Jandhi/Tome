//! District vibes: what kind of place each urban district is, which decides
//! the size of its houses and how well they are kept (their condition, see
//! `buildings_v2::condition`). The vibes and their odds live in
//! `data/district_vibes.yaml`; design in docs/plans/district_vibes.md.
//!
//! A vibe has two sides that need not agree: **sizes** (how wealthy the
//! district was when it was built) and **conditions** (how it is kept now).
//! A prosperous quarter is big houses well kept, a poor one small houses
//! worn down; a fallen one is big houses gone to ruin.
//!
//! Each district rolls its vibe on its own stream, weighted by its density
//! ring. Each house then rolls its condition from its district's vibe, after
//! a town-wide **stray** chance that makes any house decrepit or a ruin
//! regardless. Low-frequency noise over the town (`cluster`) nudges the decay
//! odds up in some streets and down in others, so neglect gathers.

use std::collections::BTreeMap;

use noise::{NoiseFn, Perlin};
use serde::Deserialize;

use crate::generator::buildings_v2::condition::Condition;
use crate::generator::buildings_v2::footprint::SizeClass;
use crate::generator::city_houses::plots::Ring;
use crate::geometry::Point2D;
use crate::noise::RNG;

/// Weight of a vibe per density ring.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RingWeights {
    pub core: f32,
    pub middle: f32,
    pub outer: f32,
}

/// House-size weights (town lots offer houses and halls; cottages only where
/// a vibe asks for them; manors stay on their own lots).
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SizeWeights {
    pub cottage: f32,
    pub house: f32,
    pub hall: f32,
}

/// Condition weights.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ConditionWeights {
    pub new: f32,
    pub aged: f32,
    pub decrepit: f32,
    pub ruin: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vibe {
    pub weight: RingWeights,
    pub sizes: SizeWeights,
    pub conditions: ConditionWeights,
}

/// Percent of every house, whatever its district.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Stray {
    pub decrepit: f32,
    pub ruin: f32,
}

/// A town fire's odds (`fire` in the YAML).
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Fire {
    /// Percent of towns that have one.
    pub chance: f32,
    /// Blocks from where it started to where it stops.
    pub radius: f32,
    /// Percent odds a house burns right where it started.
    pub peak: f32,
}

impl Fire {
    /// Whether a house at `at` burns in a fire that started at `origin`:
    /// `peak` odds there, easing off with the square of the distance to
    /// nothing at `radius`.
    pub fn burns(&self, origin: Point2D, at: Point2D, rng: &mut RNG) -> bool {
        let d = (((at.x - origin.x).pow(2) + (at.y - origin.y).pow(2)) as f32).sqrt();
        let t = (d / self.radius.max(1.0)).min(1.0);
        let odds = self.peak * (1.0 - t * t);
        (rng.rand_i32(10_000) as f32) < odds * 100.0
    }
}

/// `data/district_vibes.yaml`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VibeData {
    pub stray: Stray,
    /// How strongly the town's decay noise sways the decrepit and ruin odds
    /// (`0` = not at all, `1` = from nothing to double).
    pub cluster: f32,
    /// Wavelength of the decay noise, in blocks.
    pub cluster_scale: f32,
    pub fire: Fire,
    /// By name, in name order.
    pub vibes: BTreeMap<String, Vibe>,
}

impl VibeData {
    pub fn load() -> anyhow::Result<Self> {
        let data: VibeData = crate::data::load_yaml("district_vibes.yaml")?;
        anyhow::ensure!(!data.vibes.is_empty(), "district_vibes.yaml: no vibes");
        Ok(data)
    }

    /// A vibe for a district in `ring`, by the vibes' weights there.
    pub fn pick(&self, ring: Ring, rng: &mut RNG) -> &str {
        let options: Vec<(&str, f32)> = self
            .vibes
            .iter()
            .map(|(name, v)| {
                let w = match ring {
                    Ring::Core => v.weight.core,
                    Ring::Middle => v.weight.middle,
                    Ring::Outer => v.weight.outer,
                };
                (name.as_str(), w.max(0.0))
            })
            .collect();
        if options.iter().all(|(_, w)| *w <= 0.0) {
            return options[0].0;
        }
        let options: Vec<(&str, f32)> = options.into_iter().filter(|(_, w)| *w > 0.0).collect();
        *rng.choose_weighted_vec(&options)
    }

    /// The sizes a lot tier's `pool` offers under `vibe`, weighted: a manor
    /// pool stays as it is; a house-and-hall pool takes the vibe's weights,
    /// cottages added where it asks for them. No vibe (or all-zero weights):
    /// the pool, evenly.
    pub fn size_pool(&self, vibe: Option<&str>, pool: &[SizeClass]) -> Vec<(SizeClass, f32)> {
        let even = || pool.iter().map(|&s| (s, 1.0)).collect();
        let Some(v) = vibe.and_then(|n| self.vibes.get(n)) else { return even() };
        if pool.contains(&SizeClass::Manor) {
            return even();
        }
        let w = v.sizes;
        let out: Vec<(SizeClass, f32)> = [(SizeClass::Cottage, w.cottage), (SizeClass::House, w.house), (SizeClass::Hall, w.hall)]
            .into_iter()
            .filter(|&(s, wt)| wt > 0.0 && (pool.contains(&s) || s == SizeClass::Cottage))
            .collect();
        if out.is_empty() { even() } else { out }
    }

    /// A house's condition: the stray chance first, then its district's
    /// vibe (none: aged), its decay odds swayed by the town's decay noise at
    /// `at` (`noise`, see [`decay_noise`]).
    pub fn roll_condition(&self, vibe: Option<&str>, noise: &Perlin, at: Point2D, rng: &mut RNG) -> Condition {
        let r = rng.rand_i32(100_000) as f32 / 1000.0;
        if r < self.stray.ruin {
            return Condition::Ruin;
        }
        if r < self.stray.ruin + self.stray.decrepit {
            return Condition::Decrepit;
        }
        let Some(v) = vibe.and_then(|n| self.vibes.get(n)) else { return Condition::Aged };
        let f = self.cluster_scale.max(1.0) as f64;
        let n = (noise.get([at.x as f64 / f, at.y as f64 / f]) as f32 * 1.4).clamp(-1.0, 1.0);
        let sway = (1.0 + self.cluster * n).max(0.0);
        let c = v.conditions;
        let options = vec![
            (Condition::New, c.new),
            (Condition::Aged, c.aged),
            (Condition::Decrepit, c.decrepit * sway),
            (Condition::Ruin, c.ruin * sway),
        ];
        let options: Vec<(Condition, f32)> = options.into_iter().filter(|(_, w)| *w > 0.0).collect();
        if options.is_empty() {
            return Condition::Aged;
        }
        *rng.choose_weighted_vec(&options)
    }
}

/// The town's decay noise, from the town seed.
pub fn decay_noise(seed: i64) -> Perlin {
    Perlin::new((seed as u32) ^ 0xDECA_7000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vibes_load_and_roll() {
        let data = VibeData::load().expect("district_vibes.yaml");
        let noise = decay_noise(1);
        for name in data.vibes.keys() {
            let mut rng = RNG::new(5);
            let mut counts = [0u32; 4];
            for i in 0..2000 {
                let c = data.roll_condition(Some(name), &noise, Point2D::new(i * 7, i * 3), &mut rng);
                counts[Condition::ALL.iter().position(|&x| x == c).unwrap()] += 1;
            }
            // Every vibe lets the stray chance through.
            assert!(counts[2] > 0, "{name}: {counts:?}");
        }
        // Fallen districts decay far more than prosperous ones.
        let decay = |name: &str| {
            let mut rng = RNG::new(9);
            (0..3000).filter(|&i| matches!(data.roll_condition(Some(name), &noise, Point2D::new(i, -i), &mut rng), Condition::Decrepit | Condition::Ruin)).count()
        };
        assert!(decay("fallen") > 4 * decay("prosperous"));
        // A manor pool is untouched; a poor district's lots take cottages.
        assert_eq!(data.size_pool(Some("poor"), &[SizeClass::Manor]), vec![(SizeClass::Manor, 1.0)]);
        assert!(data.size_pool(Some("poor"), &[SizeClass::House, SizeClass::Hall]).iter().any(|(s, _)| *s == SizeClass::Cottage));
        assert_eq!(data.size_pool(None, &[SizeClass::House, SizeClass::Hall]).len(), 2);
    }
}

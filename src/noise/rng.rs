use std::hash::Hash;
use crate::util::HashMap;

use crate::geometry::{Point2D, Point3D};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Seed(pub i64);

impl From<i64> for Seed {
    fn from(value: i64) -> Self {
        Seed(value)
    }
}

pub struct RNG {
    seed: Seed,
    state: i64,
}

impl RNG {
    pub fn new(seed: impl Into<Seed>) -> Self {
        RNG { seed: seed.into(), state: 0 }
    }

    pub fn derive(&mut self) -> RNG {
        RNG {
            seed: Seed(self.next_i64()),
            state: 0,
        }
    }

    /// A stream keyed by `seed` and a name. The name is hashed with FNV-1a,
    /// which never changes between Rust versions, so a saved seed (a house
    /// spec's, say) draws the same values on every toolchain.
    /// A child stream of its own named `label`, leaving this one where it is: for a roll added
    /// to existing code that must not shift the rolls after it.
    pub fn fork(&self, label: &str) -> RNG {
        RNG::from_seed_and_string(Seed(squirrel3(self.seed, self.state)), label)
    }

    pub fn from_seed_and_string(seed: Seed, string: &str) -> Self {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in string.as_bytes() {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        Self {
            seed: Seed(seed.0 ^ hash as i64),
            state: 0,
        }
    }

    pub fn next_i64(&mut self) -> i64 {
        self.state += 1;
        squirrel3(self.seed, self.state)
    }

    pub fn rand_i32(&mut self, max : i32) -> i32 {
        (self.next_i64() & 0x7FFFFFFF) as i32 % max
    }

    pub fn rand_i32_range(&mut self, min : i32, max : i32) -> i32 {
        let range = max - min;
        (self.next_i64() & 0x7FFFFFFF) as i32 % range + min
    }

    pub fn rand_point2d(&mut self, max : Point2D) -> Point2D {
        let x = self.rand_i32(max.x);
        let y = self.rand_i32(max.y);
        Point2D::new(x, y)
    }

    pub fn rand_point2d_range(&mut self, min : Point2D, max : Point2D) -> Point2D {
        let x = self.rand_i32(max.x - min.x) + min.x;
        let y = self.rand_i32(max.y - min.y) + min.y;
        Point2D::new(x, y)
    }

    pub fn rand_point3d(&mut self, max : Point3D) -> Point3D {
        let x = self.rand_i32(max.x);
        let y = self.rand_i32(max.y);
        let z = self.rand_i32(max.z);
        Point3D::new(x, y, z)
    }

    pub fn rand_point3d_range(&mut self, min : Point3D, max : Point3D) -> Point3D {
        let x = self.rand_i32(max.x - min.x) + min.x;
        let y = self.rand_i32(max.y - min.y) + min.y;
        let z = self.rand_i32(max.z - min.z) + min.z;
        Point3D::new(x, y, z)
    }

    pub fn choose<'a, T>(&mut self, options: &'a [T]) -> &'a T {
        let index = self.rand_i32(options.len() as i32) as usize;
        &options[index]
    }

    // Choose multiple items from a slice, removing them from the options as they are chosen.
    // If count is greater than the number of options, it will return all options.
    pub fn choose_many<'a, T>(&mut self, options: &'a [T], count: usize) -> Vec<&'a T> 
    {
        if count == 0 || options.is_empty() {
            return Vec::new();
        }

        if count >= options.len() {
            return options.iter().collect();
        }

        let mut options = options.iter().collect::<Vec<_>>();

        let mut chosen = Vec::with_capacity(count);

        for _ in 0..count {
            let index = self.rand_i32(options.len() as i32) as usize;
            chosen.push(options.remove(index));
        }

        chosen
    }

    pub fn pop<T>(&mut self, options: &mut Vec<T>) -> Option<T> {
        if options.is_empty() {
            return None;
        }
        let index = self.rand_i32(options.len() as i32) as usize;
        Some(options.remove(index))
    }

    pub fn choose_weighted<'map, T>(&mut self, options: &'map HashMap<T, f32>) -> &'map T {
        let total_weight: f32 = options.values().sum();
        let mut rand_value = self.rand_i32(100000) as f32 / 100000.0 * total_weight;
        for (item, weight) in options.iter() {
            if rand_value < *weight {
                return item;
            }
            rand_value -= weight;
        }
        unreachable!()
    }

    pub fn choose_weighted_vec<'map, T>(&mut self, options: &'map Vec<(T, f32)>) -> &'map T {
        let total_weight: f32 = options.iter().map(|(_, weight)| *weight).sum();
        let mut rand_value = self.rand_i32(100000) as f32 / 100000.0 * total_weight;
        for (item, weight) in options.iter() {
            if rand_value < *weight {
                return item;
            }
            rand_value -= weight;
        }
        unreachable!()
    }

    pub fn pop_weighted<T>(&mut self, options: &mut HashMap<T, f32>) -> Option<(T, f32)>
    where
        T: Eq + std::hash::Hash + Clone,
    {
        if options.is_empty() {
            return None;
        }
        let total_weight: f32 = options.values().sum();
        let mut rand_value = self.rand_i32(100000) as f32 / 100000.0 * total_weight;
        for (item, weight) in options.iter() {
            if rand_value < *weight {
                let item_key = (*item).clone();
                let weight_value = *weight;
                options.remove(&item_key);
                return Some((item_key, weight_value));
            }
            rand_value -= weight;
        }
        unreachable!()
    }

    pub fn chance(&mut self, successes : i32, total : i32) -> bool {
        if total == 0 {
            return false;
        }
        let rand_value = self.rand_i32(total);
        rand_value < successes
    }

    pub fn percent(&mut self, percent : i32) -> bool {
        if percent < 0 || percent > 100 {
            panic!("Percent must be between 0 and 100");
        }
        let rand_value = self.rand_i32(100);
        rand_value < percent
    }

    pub fn shuffle<T>(&mut self, items : &mut [T]) {
        let len = items.len();
        for i in (1..len).rev() {
            let j = self.rand_i32(i as i32) as usize;
            items.swap(i, j);
        }
    }
}

impl From<Seed> for RNG {
    fn from(seed: Seed) -> Self {
        RNG::new(seed)
    }
}

const BIT_NOISE1 : i64 = 0x85297A4D;
const BIT_NOISE2 : i64 = 0x68E31DA4;
const BIT_NOISE3 : i64 = 0x1859C4E9;

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression guard for the squirrel3 avalanche bug (`^= BIT_NOISE3` instead
    /// of `*=`): with the broken mixing, the *first* draw from consecutive seeds
    /// clustered in the low half of the range, so weighted picks (e.g. settlement
    /// culture) almost always chose the first option regardless of the weights.
    /// Keyed exactly like `generate_settlement`'s culture selection; asserts the first
    /// draw across sequential seeds fills every decile of the range.
    #[test]
    fn first_draw_across_sequential_seeds_is_spread_out() {
        const SEEDS: i64 = 1000;
        let mut deciles = [0usize; 10];
        for seed in 0..SEEDS {
            let mut rng = RNG::from_seed_and_string(Seed(seed), "culture_select");
            let u = rng.rand_i32(100000) as f64 / 100000.0;
            deciles[((u * 10.0) as usize).min(9)] += 1;
        }
        let expected = SEEDS as usize / 10;
        for (i, &count) in deciles.iter().enumerate() {
            assert!(
                count > expected / 2 && count < expected * 2,
                "decile {i} has {count} of ~{expected} first draws — biased RNG: {deciles:?}"
            );
        }
    }
}

fn squirrel3(seed : Seed, position : i64) -> i64 {
    // Wrapping ops: the multiplies overflow by design (that's the bit mixing);
    // plain `*`/`+` would panic in debug builds.
    let mut noise = position;
    noise = noise.wrapping_mul(BIT_NOISE1);
    noise = noise.wrapping_add(seed.0);
    noise ^= noise >> 8;
    noise = noise.wrapping_add(BIT_NOISE2);
    noise ^= noise << 8;
    noise = noise.wrapping_mul(BIT_NOISE3);
    noise ^= noise >> 8;
    noise
}
#[cfg(test)]
mod keyed_stream_tests {
    use super::*;

    #[test]
    fn keyed_streams_are_pinned_across_toolchains() {
        // FNV-1a("roof") is fixed by its definition. If this changes, every
        // saved seed and house spec builds something else.
        assert_eq!(RNG::from_seed_and_string(Seed(0), "roof").seed.0 as u64, 0xa3550b1ff0c47f8f);
        assert_eq!(RNG::from_seed_and_string(Seed(5), "roof").seed.0 as u64, 0xa3550b1ff0c47f8f ^ 5);
    }
}

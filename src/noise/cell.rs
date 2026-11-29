//! Stateless per-cell noise: a hash of a cell into [0, 1) and smooth value
//! noise built on it. Same cell and salt, same value, so patterns stay put
//! however many other draws a generator takes.

use crate::geometry::Point2D;

/// A hash of a cell into [0, 1).
pub fn hash01(x: i32, z: i32, salt: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (z as u32).wrapping_mul(0x85EB_CA77) ^ salt.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65536.0
}

/// Smooth value noise in [0, 1): hashed corners `scale` cells apart, blended,
/// so neighbouring cells agree and patches form instead of speckle.
pub fn value_noise(c: Point2D, scale: i32, salt: u32) -> f32 {
    let (gx, gz) = (c.x.div_euclid(scale), c.y.div_euclid(scale));
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let tx = smooth(c.x.rem_euclid(scale) as f32 / scale as f32);
    let tz = smooth(c.y.rem_euclid(scale) as f32 / scale as f32);
    let a = hash01(gx, gz, salt) * (1.0 - tx) + hash01(gx + 1, gz, salt) * tx;
    let b = hash01(gx, gz + 1, salt) * (1.0 - tx) + hash01(gx + 1, gz + 1, salt) * tx;
    a * (1.0 - tz) + b * tz
}

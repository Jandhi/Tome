//! Signs of neglect that grow on a house rather than break it: cobwebs in
//! upper corners and the attic, vines down damp walls, plants at the wall
//! foot and on floors open to the sky. Shared by decrepit houses and ruins
//! (`rate` scales how much).

use crate::editor::Editor;
use crate::geometry::{Point2D, Point3D};
use crate::minecraft::Block;
use crate::noise::RNG;
use crate::util::{HashMap, HashSet};

use super::{is_air, HouseParts};
use crate::generator::buildings_v2::rooms::RoomRole;
use crate::generator::buildings_v2::walls::{segment_cells, OpeningKind};

/// Chance a room's upper corner holds a cobweb (times `rate`).
const CORNER_WEB: f32 = 0.3;
/// Raw wetness (weathering's score) a wall cell needs to grow vines.
const VINE_WET: f32 = 0.25;
/// Chance a wall-foot cell grows a plant (times `rate`).
const FOOT_PLANT: f32 = 0.22;

fn roll(rng: &mut RNG, p: f32) -> bool {
    (rng.rand_i32(10_000) as f32) < p * 10_000.0
}

async fn place(editor: &Editor, id: &str, p: Point3D) {
    editor.place_block_forced(&Block::from_id(id.into()), p).await;
}

/// Cobwebs in the upper corners of rooms with a ceiling still over them, and
/// in the attic's eaves and under its ridge (never where anyone stands or
/// over a stair). Returns how many.
pub async fn cobwebs(editor: &Editor, parts: &HouseParts<'_>, keep_out: &HashSet<Point2D>, rng: &mut RNG, rate: f32) -> u32 {
    let roof: HashSet<Point3D> = parts.roof_cells.iter().copied().collect();
    let mut n = 0;
    let mut attic: Vec<Point3D> = Vec::new();
    for room in &parts.room_plan.rooms {
        let (lo, hi) = (room.interior.min(), room.interior.max());
        if room.interior.size.x <= 0 || room.interior.size.y <= 0 {
            continue;
        }
        let floor_y = parts.frame.floor_y(room.floor);
        if room.role == RoomRole::Attic {
            // Under the roof: in the eave crawlspace (too low to stand in)
            // or at least two rows up.
            for c in room.interior.iter() {
                if keep_out.contains(&c) {
                    continue;
                }
                for y in floor_y..floor_y + 6 {
                    let p = Point3D::new(c.x, y, c.y);
                    // Under a roof block that is still there (a roof hole or a
                    // ruin's collapse can have taken the one placed above).
                    let up = p + Point3D::new(0, 1, 0);
                    if roof.contains(&up) && !is_air(editor, up) && is_air(editor, p) && walls_beside(editor, p) >= 1 && (y == floor_y || y >= floor_y + 2) {
                        attic.push(p);
                    }
                }
            }
            continue;
        }
        let y = parts.frame.ceiling_y(room.floor) - 1;
        for c in [lo, Point2D::new(hi.x, lo.y), Point2D::new(lo.x, hi.y), hi] {
            let p = Point3D::new(c.x, y, c.y);
            // A real corner: ceiling above, wall on two sides (a ruin may have
            // lost either).
            if keep_out.contains(&c) || !is_air(editor, p) || is_air(editor, p + Point3D::new(0, 1, 0)) || walls_beside(editor, p) < 2 {
                continue;
            }
            if roll(rng, CORNER_WEB * rate) {
                place(editor, "minecraft:cobweb", p).await;
                n += 1;
            }
        }
    }
    attic.sort_by_key(|p| (p.x, p.y, p.z));
    attic.dedup();
    rng.shuffle(&mut attic);
    let want = ((2 + rng.rand_i32(4)) as f32 * rate).round() as usize;
    for &p in attic.iter().take(want) {
        place(editor, "minecraft:cobweb", p).await;
        n += 1;
    }
    n
}

/// How many of `p`'s four sides have a block against them: a web needs
/// something to span.
fn walls_beside(editor: &Editor, p: Point3D) -> usize {
    [Point3D::new(1, 0, 0), Point3D::new(-1, 0, 0), Point3D::new(0, 0, 1), Point3D::new(0, 0, -1)]
        .iter()
        .filter(|d| !is_air(editor, p + **d))
        .count()
}

/// Vines hanging down the outside of the wettest wall cells (weathering's
/// wet score, `wet`), 1-3 blocks long, away from openings. Returns how many
/// vine blocks.
pub async fn vines(editor: &Editor, parts: &HouseParts<'_>, wet: &HashMap<Point3D, f32>, rng: &mut RNG, rate: f32) -> u32 {
    // (wetness, wall cell, outside cell, attached side)
    let mut candidates: Vec<(f32, Point3D, Point3D, String)> = Vec::new();
    for seg in &parts.walls.segments {
        let cells = segment_cells(seg);
        let inward = Point3D::from(seg.facing);
        for (idx, c) in cells.iter().enumerate() {
            let near_opening = seg.openings.iter().any(|o| idx as i64 >= o.offset as i64 - 1 && (idx as i64) <= (o.offset + o.width) as i64);
            if near_opening {
                continue;
            }
            for ry in 0..(seg.height + seg.knee) as i32 {
                let p = Point3D::new(c.x, seg.base_y + ry, c.y);
                let Some(&w) = wet.get(&p) else { continue };
                if w < VINE_WET || !full_block(editor, p) {
                    continue;
                }
                let q = p - inward;
                if is_air(editor, q) {
                    candidates.push((w, p, q, seg.facing.to_string()));
                }
            }
        }
    }
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1.x, a.1.y, a.1.z).cmp(&(b.1.x, b.1.y, b.1.z))));
    let want = ((2 + rng.rand_i32(4)) as f32 * rate).round() as usize;
    let mut taken: Vec<Point3D> = Vec::new();
    let mut n = 0;
    for (_, p, q, side) in candidates {
        if taken.len() >= want {
            break;
        }
        if taken.iter().any(|t| (t.x - q.x).abs() + (t.z - q.z).abs() < 3) {
            continue;
        }
        taken.push(q);
        let length = 1 + rng.rand_i32(3);
        let id = format!("minecraft:vine[{side}=true]");
        for k in 0..length {
            let (at, wall) = (q - Point3D::new(0, k, 0), p - Point3D::new(0, k, 0));
            if !is_air(editor, at) || !full_block(editor, wall) {
                break;
            }
            editor.place_block_forced(&crate::minecraft::string_to_block(&id).expect("vine"), at).await;
            n += 1;
        }
    }
    n
}

/// Grass and ferns (dead bushes on sand) in the ground along the outside of
/// the ground-floor walls, never in front of a door. Returns how many.
pub async fn wall_foot_plants(editor: &Editor, parts: &HouseParts<'_>, rng: &mut RNG, rate: f32) -> u32 {
    let mut n = 0;
    for seg in parts.walls.segments.iter().filter(|s| s.floor == 0) {
        let cells = segment_cells(seg);
        let out: Point2D = (-seg.facing).into();
        for (idx, c) in cells.iter().enumerate() {
            let by_door = seg.openings.iter().any(|o| {
                matches!(o.kind, OpeningKind::Door(_)) && idx as i64 >= o.offset as i64 - 1 && (idx as i64) <= (o.offset + o.width) as i64
            });
            if by_door {
                continue;
            }
            let q = *c + out;
            // The first air above ground near the house's floor.
            let Some(y) = (seg.base_y - 4..=seg.base_y + 1).rev().find(|&y| {
                is_air(editor, Point3D::new(q.x, y, q.y)) && !is_air(editor, Point3D::new(q.x, y - 1, q.y))
            }) else {
                continue;
            };
            let p = Point3D::new(q.x, y, q.y);
            let ground = super::block_at(editor, p - Point3D::new(0, 1, 0)).map(|id| id.as_str().trim_start_matches("minecraft:").to_string());
            let plant = match ground.as_deref() {
                Some("grass_block" | "dirt" | "podzol" | "coarse_dirt" | "rooted_dirt" | "moss_block") => {
                    if rng.rand_i32(3) == 0 { "minecraft:fern" } else { "minecraft:short_grass" }
                }
                Some("sand" | "red_sand") => "minecraft:dead_bush",
                _ => continue,
            };
            if roll(rng, FOOT_PLANT * rate) {
                place(editor, plant, p).await;
                n += 1;
            }
        }
    }
    n
}

/// Grass, ferns and moss carpet on the wet floors a ruin left open to the
/// sky (`open`: the top surviving block of each such column). Returns how many.
pub async fn open_floor_plants(editor: &Editor, open: &[Point3D], wet: &HashMap<Point3D, f32>, rng: &mut RNG) -> u32 {
    let mut n = 0;
    for &p in open {
        let w = wet.get(&p).copied().unwrap_or(0.0);
        let above = p + Point3D::new(0, 1, 0);
        if w < 0.15 || !full_block(editor, p) || !is_air(editor, above) {
            continue;
        }
        let pick = rng.rand_i32(100);
        let chance = ((w - 0.15) * 120.0).min(45.0) as i32;
        if pick >= chance {
            continue;
        }
        let plant = match pick % 5 {
            0 => "minecraft:moss_carpet",
            1 => "minecraft:fern",
            _ => "minecraft:short_grass",
        };
        place(editor, plant, above).await;
        n += 1;
    }
    n
}

/// Whether `p` holds a plain full block (no stairs, slabs, glass, doors,
/// fences, panes, plants or other partial blocks).
pub(crate) fn full_block(editor: &Editor, p: Point3D) -> bool {
    let Some(id) = super::block_at(editor, p) else { return false };
    let name = id.as_str().trim_start_matches("minecraft:");
    if id.is_air() || id.is_liquid() {
        return false;
    }
    const PARTIAL: [&str; 23] = [
        "stairs", "slab", "glass", "door", "fence", "pane", "wall", "banner", "sign", "carpet", "torch", "lantern",
        "button", "plate", "ladder", "vine", "cobweb", "short_grass", "tall_grass", "fern", "bush", "flower", "bars",
    ];
    !PARTIAL.iter().any(|k| name.contains(k))
}

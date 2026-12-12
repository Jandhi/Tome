//! `--save`: render a box of a Minecraft save (a world folder) straight from its
//! region files, no server needed.
//!
//! Reads `region/r.<x>.<z>.mca` (Anvil: a 4 KiB sector table, then each chunk as
//! length + compression byte + NBT) into the same [`Chunk`] the GDMC server
//! sends, so only 1.18+ worlds (`sections` / `block_states`) load; chunks that
//! don't parse (older formats, half-generated chunks) are skipped and counted.
//! Every non-air block from a few blocks below the natural ground (per column,
//! so caves are left out) up to the top goes into a [`Scene`], minus blocks
//! buried on all six sides,
//! which is then saved and rendered like any other scene.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::Context;

use crate::geometry::{Point2D, Point3D, Rect2D, Rect3D};
use crate::minecraft::chunk::{Block as NbtBlock, Chunk};
use crate::render::light::Lighting;
use crate::render::shape::Shape;
use crate::render::Scene;

/// Default box side, centred on the world spawn, when no `--region` is given.
const DEFAULT_SIZE: i32 = 256;
/// Blocks kept below the lowest natural ground next to a column.
const DEPTH_BELOW_SURFACE: i32 = 4;

/// `--save <world_dir> [out_dir] [--region x,z,w,h] [--px N] [--light <mode>]`.
pub fn render_save(
    world_dir: &str,
    out_dir: Option<&str>,
    region: Option<Rect2D>,
    px: Option<u32>,
    lighting: Option<Lighting>,
) -> anyhow::Result<()> {
    let world_dir = Path::new(world_dir);
    anyhow::ensure!(world_dir.join("region").is_dir(), "{} has no region/ folder (not a world save?)", world_dir.display());
    let region = match region {
        Some(r) => r,
        None => {
            let (sx, sz) = spawn(world_dir).unwrap_or((0, 0));
            println!("No --region given: {DEFAULT_SIZE}x{DEFAULT_SIZE} around spawn ({sx}, {sz})");
            Rect2D::new(Point2D::new(sx - DEFAULT_SIZE / 2, sz - DEFAULT_SIZE / 2), Point2D::new(DEFAULT_SIZE, DEFAULT_SIZE))
        }
    };
    let out_dir: PathBuf = match out_dir {
        Some(d) => d.into(),
        None => {
            let name = world_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "world".into());
            PathBuf::from("output/saves").join(name).join(format!(
                "{}_{}_{}x{}",
                region.min().x,
                region.min().y,
                region.size.x,
                region.size.y
            ))
        }
    };

    let t = std::time::Instant::now();
    let world = SaveBlocks::load(world_dir, region)?;
    println!(
        "Read {} chunks ({} skipped: unreadable or pre-1.18) in {:.1?}",
        world.sections.len_chunks,
        world.skipped,
        t.elapsed()
    );
    anyhow::ensure!(world.sections.len_chunks > 0, "no readable chunks in that region of {}", world_dir.display());

    let scene = world.to_scene(region);
    println!("Scene: {} blocks, {} block kinds", scene.blocks.len(), scene.palette.len());
    let scene_path = out_dir.join("world.scene");
    scene.save(&scene_path)?;
    println!("Saved {}", scene_path.display());
    super::render::render_saved_scene(
        scene_path.to_str().context("output path is not UTF-8")?,
        Some(out_dir.to_str().context("output path is not UTF-8")?),
        lighting,
        None,
        px,
    )
}

/// The world spawn from `level.dat` (`Data.SpawnX/Z`, or `Data.spawn.pos` in
/// newer versions).
fn spawn(world_dir: &Path) -> Option<(i32, i32)> {
    use fastnbt::Value;
    let file = std::fs::File::open(world_dir.join("level.dat")).ok()?;
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(file).read_to_end(&mut bytes).ok()?;
    let root: Value = fastnbt::from_bytes(&bytes).ok()?;
    let Value::Compound(root) = root else { return None };
    let Some(Value::Compound(data)) = root.get("Data") else { return None };
    let int = |v: Option<&Value>| match v {
        Some(Value::Int(i)) => Some(*i),
        _ => None,
    };
    if let (Some(x), Some(z)) = (int(data.get("SpawnX")), int(data.get("SpawnZ"))) {
        return Some((x, z));
    }
    if let Some(Value::Compound(sp)) = data.get("spawn") {
        if let Some(Value::IntArray(pos)) = sp.get("pos") {
            let p: Vec<i32> = pos.iter().copied().collect();
            if p.len() == 3 {
                return Some((p[0], p[2]));
            }
        }
    }
    None
}

/// Decoded chunk sections: `(chunk x, section y, chunk z)` -> 4096 block
/// strings indices into `palette`, indexed `(y * 16 + z) * 16 + x`.
struct Sections {
    palette: Vec<String>,
    index: HashMap<String, u32>,
    cells: HashMap<(i32, i32, i32), Vec<u32>>,
    len_chunks: usize,
}

impl Sections {
    fn intern(&mut self, b: &NbtBlock) -> u32 {
        let mut s = b.name.clone();
        if let Some(props) = &b.properties {
            let mut kv: Vec<_> = props.iter().collect();
            kv.sort();
            let parts: Vec<String> = kv.into_iter().map(|(k, v)| format!("{k}={v}")).collect();
            s = format!("{s}[{}]", parts.join(","));
        }
        if let Some(&i) = self.index.get(&s) {
            return i;
        }
        let i = self.palette.len() as u32;
        self.index.insert(s.clone(), i);
        self.palette.push(s);
        i
    }

    fn add_chunk(&mut self, chunk: &Chunk) {
        for sec in &chunk.sections {
            let Some(states) = &sec.block_states else { continue };
            if states.palette.is_empty() {
                continue;
            }
            let ids: Vec<u32> = states.palette.iter().map(|b| self.intern(b)).collect();
            if ids.len() == 1 && self.palette[ids[0] as usize].ends_with(":air") {
                continue;
            }
            let cells = match &states.data {
                None => vec![ids[0]; 4096],
                Some(data) => {
                    // Indices never span two longs (1.16+); at least 4 bits each.
                    let bits = (usize::BITS - (ids.len() - 1).leading_zeros()).max(4) as usize;
                    let per_long = 64 / bits;
                    let mask = (1u64 << bits) - 1;
                    (0..4096)
                        .map(|i| {
                            let long = data.get(i / per_long).copied().unwrap_or(0) as u64;
                            let idx = ((long >> ((i % per_long) * bits)) & mask) as usize;
                            ids.get(idx).copied().unwrap_or(ids[0])
                        })
                        .collect()
                }
            };
            self.cells.insert((chunk.x_pos, sec.y, chunk.z_pos), cells);
        }
        self.len_chunks += 1;
    }

    fn get_idx(&self, x: i32, y: i32, z: i32) -> Option<u32> {
        let cells = self.cells.get(&(x.div_euclid(16), y.div_euclid(16), z.div_euclid(16)))?;
        Some(cells[((y.rem_euclid(16) * 16 + z.rem_euclid(16)) * 16 + x.rem_euclid(16)) as usize])
    }

    fn get(&self, x: i32, y: i32, z: i32) -> Option<&str> {
        self.get_idx(x, y, z).map(|i| self.palette[i as usize].as_str()).filter(|s| !is_air(s))
    }
}

struct SaveBlocks {
    sections: Sections,
    skipped: usize,
}

impl SaveBlocks {
    /// Every chunk overlapping `region` (plus a one-block rim for culling).
    fn load(world_dir: &Path, region: Rect2D) -> anyhow::Result<SaveBlocks> {
        let (cx0, cz0) = ((region.min().x - 1).div_euclid(16), (region.min().y - 1).div_euclid(16));
        let (cx1, cz1) = ((region.max().x + 1).div_euclid(16), (region.max().y + 1).div_euclid(16));
        let mut sections = Sections { palette: Vec::new(), index: HashMap::new(), cells: HashMap::new(), len_chunks: 0 };
        let mut skipped = 0;
        for rx in cx0.div_euclid(32)..=cx1.div_euclid(32) {
            for rz in cz0.div_euclid(32)..=cz1.div_euclid(32) {
                let path = world_dir.join("region").join(format!("r.{rx}.{rz}.mca"));
                let Ok(bytes) = std::fs::read(&path) else { continue };
                if bytes.len() < 8192 {
                    continue;
                }
                for cx in (rx * 32).max(cx0)..=(rx * 32 + 31).min(cx1) {
                    for cz in (rz * 32).max(cz0)..=(rz * 32 + 31).min(cz1) {
                        match read_chunk(&bytes, cx.rem_euclid(32), cz.rem_euclid(32)) {
                            Ok(Some(chunk)) => sections.add_chunk(&chunk),
                            Ok(None) => {}
                            Err(e) => {
                                log::debug!("chunk {cx},{cz} in {}: {e:#}", path.display());
                                skipped += 1;
                            }
                        }
                    }
                }
            }
        }
        Ok(SaveBlocks { sections, skipped })
    }

    fn to_scene(&self, region: Rect2D) -> Scene {
        let s = &self.sections;
        let ys = s.cells.keys().map(|k| k.1);
        let (y_lo, y_hi) = (ys.clone().min().unwrap_or(0) * 16, ys.max().unwrap_or(0) * 16 + 15);
        let opaque: Vec<bool> = s.palette.iter().map(|b| is_opaque(b)).collect();
        // Top of the natural ground per column (one-block rim for neighbours),
        // ignoring buildings, trees and water standing on it.
        let (x0, z0) = (region.min().x - 1, region.min().y - 1);
        let (w, d) = (region.size.x + 2, region.size.y + 2);
        let mut ground = vec![i32::MAX; (w * d) as usize];
        for x in 0..w {
            for z in 0..d {
                if let Some(y) = (y_lo..=y_hi).rev().find(|&y| s.get_idx(x0 + x, y, z0 + z).is_some_and(|i| opaque[i as usize])) {
                    ground[(x * d + z) as usize] = y;
                }
            }
        }
        let ground_at = |x: i32, z: i32| ground[((x - x0) * d + (z - z0)) as usize];
        // Per column: keep from a few blocks below the lowest ground around it,
        // so cliffs show solid faces but caves and the deep underground don't.
        let floor_at = |x: i32, z: i32| {
            let g = [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)].iter().map(|&(dx, dz)| ground_at(x + dx, z + dz)).min().unwrap();
            if g == i32::MAX { y_lo } else { (g - DEPTH_BELOW_SURFACE).max(y_lo) }
        };
        let mut low = i32::MAX;
        for x in region.min().x..=region.max().x {
            for z in region.min().y..=region.max().y {
                low = low.min(floor_at(x, z));
            }
        }
        let bounds = Rect3D::from_points(
            Point3D::new(region.min().x, low, region.min().y),
            Point3D::new(region.max().x, y_hi, region.max().y),
        );
        let mut scene = Scene::new(bounds);
        for x in region.min().x..=region.max().x {
            for z in region.min().y..=region.max().y {
                let floor = floor_at(x, z);
                for y in floor..=y_hi {
                    let Some(b) = s.get(x, y, z) else { continue };
                    // Below the column's floor counts as solid, so the floor layer culls too.
                    let buried = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)]
                            .iter()
                            .all(|&(dx, dy, dz)| {
                                y + dy < floor || s.get_idx(x + dx, y + dy, z + dz).is_some_and(|i| opaque[i as usize])
                            });
                    if !buried {
                        scene.insert(Point3D::new(x, y, z), b);
                    }
                }
            }
        }
        scene
    }
}

/// One chunk from a region file's bytes, `Ok(None)` when it was never saved.
fn read_chunk(region: &[u8], lx: i32, lz: i32) -> anyhow::Result<Option<Chunk>> {
    let entry = 4 * (lx + lz * 32) as usize;
    let loc = u32::from_be_bytes([0, region[entry], region[entry + 1], region[entry + 2]]) as usize;
    if loc == 0 || region[entry + 3] == 0 {
        return Ok(None);
    }
    let start = loc * 4096;
    anyhow::ensure!(start + 5 <= region.len(), "sector past end of file");
    let len = u32::from_be_bytes(region[start..start + 4].try_into()?) as usize;
    anyhow::ensure!(len >= 1 && start + 4 + len <= region.len(), "chunk past end of file");
    let body = &region[start + 5..start + 4 + len];
    let mut nbt = Vec::new();
    match region[start + 4] {
        1 => {
            flate2::read::GzDecoder::new(body).read_to_end(&mut nbt)?;
        }
        2 => {
            flate2::read::ZlibDecoder::new(body).read_to_end(&mut nbt)?;
        }
        3 => nbt.extend_from_slice(body),
        c => anyhow::bail!("unsupported chunk compression {c} (external or LZ4)"),
    }
    Ok(Some(fastnbt::from_bytes(&nbt)?))
}

fn is_air(b: &str) -> bool {
    matches!(Scene::strip_state(b), "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air")
}

/// A full cube nothing can be seen through, so it hides the face it touches.
/// Deliberately short: natural ground only, so a block the renderer would draw
/// as something smaller (crops, cane, lanterns) never hides what is under it.
fn is_opaque(b: &str) -> bool {
    let id = Scene::strip_state(b).trim_start_matches("minecraft:");
    const EXACT: [&str; 16] = [
        "stone", "dirt", "coarse_dirt", "rooted_dirt", "grass_block", "podzol", "mycelium", "gravel", "sand", "red_sand",
        "clay", "calcite", "tuff", "mud", "snow_block", "bedrock",
    ];
    const ENDS: [&str; 7] = ["_ore", "deepslate", "granite", "diorite", "andesite", "terracotta", "sandstone"];
    (EXACT.contains(&id) || ENDS.iter().any(|e| id.ends_with(e))) && Shape::from_block(b).is_full()
}

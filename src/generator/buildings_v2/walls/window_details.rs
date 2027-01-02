//! Window details: small pieces one block outside a window so it is not just
//! glass flush in the wall plane.
//!
//! - **Shutters**: open trapdoors against the wall either side of the window,
//!   the window's full height, in the palette's wood.
//! - **Sill**: an upside-down stair (or a top slab) under the window, one
//!   block out, one cell wider than the window each side. Upper floors only:
//!   on the ground floor it would stand on the grass like a step.
//! - **Flower box**: under the window, a block of soil one out with a plant
//!   on it, its front and ends closed by open trapdoors, so the box reads as
//!   a wooden planter from the street. On the ground floor it is a raised
//!   bed, so every cell of it needs the ground right underneath.
//! - **Hood**: a stair over the window, one out, sloping down and away from
//!   the wall like a little drip roof.
//!
//! [`WindowDetails`] picks one treatment for every window (to compare them)
//! or `mix`, which rolls a kit per house and varies it per storey and per
//! window from the house's own `window_details` stream.
//!
//! Windows with a single wall cell between them are planned together: they
//! share the shutter in the gap and a flower box runs on under all of them. A
//! window takes both its shutters or neither.
//!
//! Runs once the openings are in, before weathering. It only fills air
//! outside the house: never a cell of the footprint on any floor (a lower
//! wing's roof, a jetty), another window or door, the terrain, another
//! building, or, on the ground floor, a road. The way out of every
//! ground-floor door (its ramp included) stays clear, and so do the cells
//! beside a manor's front door where its family banners hang. The wooden
//! pieces are recorded into the shell so they weather; soil and plants are
//! not. Cells with a piece standing on the ground come back in
//! [`WindowPieces::ground_cells`] for the pipeline to claim.

use serde::{Deserialize, Serialize};

use crate::util::{HashMap, HashSet};

use crate::editor::World;
use crate::generator::BuildClaim;
use crate::generator::materials::{MaterialId, MaterialPlacer, MaterialRole, Placer};
use crate::geometry::{Cardinal, Point2D, Point3D};
use crate::minecraft::{string_to_block, BlockForm};

use super::super::door_ramp::{door_entrances, DoorRamp, RampKind};
use super::super::frame::Frame;
use super::super::pipeline::BuildCtx;
use super::super::Culture;
use super::segments::{segment_cells, Opening, OpeningKind, WallSegments};

#[cfg(test)]
mod tests;

/// Which details a house's windows get.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowDetails {
    /// Glass in the wall plane, nothing outside.
    #[default]
    Plain,
    /// Trapdoor shutters on every window.
    Shutters,
    /// A stair sill under every window.
    Sills,
    /// A flower box under every window.
    FlowerBoxes,
    /// A stair hood over every window.
    Hoods,
    /// A kit rolled per house, varied per storey and window.
    Mix,
}

/// What goes under a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Under {
    None,
    StairSill,
    SlabSill,
}

/// One storey's treatment.
#[derive(Debug, Clone, Copy)]
struct Storey {
    shutters: bool,
    under: Under,
    /// Percent of this storey's windows that take a flower box in place of
    /// `under` (0 for none).
    box_chance: u32,
    hood: bool,
}

impl Storey {
    const PLAIN: Storey = Storey { shutters: false, under: Under::None, box_chance: 0, hood: false };
}

/// Plants for a culture's flower boxes.
fn plants(culture: Culture) -> &'static [&'static str] {
    match culture {
        Culture::Medieval => &[
            "minecraft:poppy",
            "minecraft:red_tulip",
            "minecraft:orange_tulip",
            "minecraft:white_tulip",
            "minecraft:pink_tulip",
            "minecraft:cornflower",
            "minecraft:oxeye_daisy",
            "minecraft:azure_bluet",
            "minecraft:allium",
            "minecraft:lily_of_the_valley",
            "minecraft:fern",
        ],
        Culture::Desert => &["minecraft:dead_bush", "minecraft:short_dry_grass", "minecraft:poppy", "minecraft:orange_tulip"],
        Culture::Japanese => &["minecraft:fern", "minecraft:azure_bluet", "minecraft:lily_of_the_valley", "minecraft:pink_tulip"],
    }
}

/// Every storey's treatment, per floor index.
fn plan(details: WindowDetails, floors: u32, rng: &mut crate::noise::RNG) -> Vec<Storey> {
    let all = |s: Storey| vec![s; floors as usize];
    match details {
        WindowDetails::Plain => all(Storey::PLAIN),
        WindowDetails::Shutters => all(Storey { shutters: true, ..Storey::PLAIN }),
        WindowDetails::Sills => all(Storey { under: Under::StairSill, ..Storey::PLAIN }),
        WindowDetails::FlowerBoxes => all(Storey { box_chance: 100, ..Storey::PLAIN }),
        WindowDetails::Hoods => all(Storey { hood: true, ..Storey::PLAIN }),
        WindowDetails::Mix => {
            // One main treatment per house, so a facade reads as one idea
            // (sills and hoods on every storey stack into ledges), plus a
            // lighter extra: a slab sill under shutters, boxes on some sills.
            let main = rng.rand_i32_range(0, 100);
            let slab = rng.percent(50);
            let extra = rng.percent(45);
            let shutters_ground_only = rng.percent(35);
            let sill = if slab { Under::SlabSill } else { Under::StairSill };
            (0..floors)
                .map(|f| {
                    let ground = f == 0;
                    let top = f + 1 == floors && floors > 1;
                    match main {
                        // Shutters, on every storey or the ground floor only.
                        0..=34 => Storey {
                            shutters: ground || !shutters_ground_only,
                            under: if extra { Under::SlabSill } else { Under::None },
                            ..Storey::PLAIN
                        },
                        // Sills, with flower boxes on some upper windows.
                        35..=69 => Storey { under: sill, box_chance: if extra && !ground { 50 } else { 0 }, ..Storey::PLAIN },
                        // Flower boxes on most windows.
                        70..=84 => Storey { box_chance: if ground { 50 } else { 70 }, ..Storey::PLAIN },
                        // Hoods, under the eaves left out.
                        _ => Storey { hood: !top, ..Storey::PLAIN },
                    }
                })
                .collect()
        }
    }
}

/// The first of `roles` the palette has whose material can make `form`.
fn material_with(ctx: &BuildCtx<'_>, roles: &[MaterialRole], form: BlockForm) -> Option<MaterialId> {
    roles.iter().filter_map(|r| ctx.palette.get_material(*r)).find(|m| ctx.data.materials.get(*m).is_some_and(|mat| mat.has_form(&form))).cloned()
}

fn cardinal_of(d: Point2D) -> Cardinal {
    match (d.x.signum(), d.y.signum()) {
        (1, _) => Cardinal::East,
        (-1, _) => Cardinal::West,
        (_, 1) => Cardinal::South,
        _ => Cardinal::North,
    }
}

fn state(pairs: &[(&str, String)]) -> std::collections::HashMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

/// What [`place_window_details`] leaves to the pipeline.
#[derive(Debug, Default)]
pub struct WindowPieces {
    /// Every flower box's soil cell and the plant on it, placed by
    /// [`plant_window_boxes`] once the shell recording is stopped (they are
    /// not walls to weather).
    boxes: Vec<(Point3D, &'static str)>,
    /// Cells where a piece stands on the ground, to claim for the house so no
    /// prop or road replaces it.
    pub ground_cells: HashSet<Point2D>,
}

/// Columns people walk through to get out of the ground-floor doors, each with
/// the highest y that must stay free: the cells in front of a door, its ramp
/// with headroom, and where the ramp lets out.
fn walkways(wall_segs: &WallSegments, ramps: &[DoorRamp], world: &World) -> HashMap<Point2D, i32> {
    let mut clear: HashMap<Point2D, i32> = HashMap::default();
    let mut keep = |p: Point2D, top: i32| {
        let t = clear.entry(p).or_insert(top);
        *t = (*t).max(top);
    };
    for (seg, o) in wall_segs.doors().filter(|(s, _)| s.floor == 0) {
        let out: Point2D = (-seg.facing).into();
        for &cell in segment_cells(seg).iter().skip(o.offset as usize).take(o.width as usize) {
            keep(cell + out, seg.base_y + 2);
            keep(cell + out * 2, seg.base_y + 2);
        }
    }
    for ramp in ramps {
        // A descending ramp is dug into the ground, carved open to two above it.
        let carved = |terrain_y: i32| if ramp.kind == RampKind::Descending { terrain_y + 2 } else { i32::MIN };
        let mut tile = |cell: Point2D, top: i32, terrain_y: i32, pair_terrain_y: Option<i32>| {
            keep(cell, top.max(carved(terrain_y)));
            if let Some(t) = pair_terrain_y {
                keep(cell + ramp.wide_dir.into(), top.max(carved(t)));
            }
        };
        tile(ramp.landing_cell, ramp.landing_y + 2, ramp.landing_terrain_y, ramp.landing_pair_terrain_y);
        // Standing on a tile at `y` takes up y + 1 and y + 2, and climbing
        // from it to the next one y + 3.
        for s in ramp.platform_extension.iter().chain(&ramp.steps) {
            tile(s.cell, s.y + 3, s.terrain_y, s.pair_terrain_y);
        }
    }
    for p in door_entrances(wall_segs, ramps) {
        if let Some(h) = world.get_height_at(p) {
            keep(p, h + 1);
        }
    }
    clear
}

/// The windows of one segment in groups of neighbours with a single wall cell
/// between them, in order along the wall.
fn window_groups(mut windows: Vec<&Opening>) -> Vec<Vec<&Opening>> {
    windows.sort_by_key(|o| o.offset);
    let mut groups: Vec<Vec<&Opening>> = Vec::new();
    for o in windows {
        match groups.last_mut() {
            Some(g) if g.last().is_some_and(|p| p.offset + p.width + 1 == o.offset && (p.y_offset, p.height) == (o.y_offset, o.height)) => g.push(o),
            _ => groups.push(vec![o]),
        }
    }
    groups
}

/// Place window details for every window of the house. `ctx.rng` should be
/// the house's own `window_details` stream. `ramps` are the door ramps about
/// to be placed, `banner_cells` the cells the family banners will take
/// (`exterior::banner_cells`, empty for a house without). Every block placed
/// here is a shell block; the flower boxes' soil and plants come back to be
/// placed with [`plant_window_boxes`].
pub async fn place_window_details(
    ctx: &mut BuildCtx<'_>,
    frame: &Frame,
    wall_segs: &WallSegments,
    ramps: &[DoorRamp],
    banner_cells: &[Point3D],
    details: WindowDetails,
    culture: Culture,
) -> WindowPieces {
    if details == WindowDetails::Plain {
        return WindowPieces::default();
    }
    let floors = frame.max_floors().max(1);
    let storeys = plan(details, floors, &mut *ctx.rng);
    let mut rng = ctx.rng.derive();

    // Shutters and boxes in the trim wood; sills and hoods in the trim wood
    // for timber cultures, the stone elsewhere.
    let wood_roles = [MaterialRole::PrimaryWood, MaterialRole::SecondaryWood];
    let trim_roles: &[MaterialRole] = match culture {
        Culture::Desert => &[MaterialRole::PrimaryStone, MaterialRole::SecondaryStone, MaterialRole::PrimaryWood],
        _ => &[MaterialRole::PrimaryWood, MaterialRole::SecondaryWood],
    };
    let trapdoor_id = material_with(ctx, &wood_roles, BlockForm::Trapdoor);
    let stair_id = material_with(ctx, trim_roles, BlockForm::Stairs);
    let slab_id = material_with(ctx, trim_roles, BlockForm::Slab).or_else(|| stair_id.clone());

    let editor = &*ctx.editor;
    let data = ctx.data;
    let mut r1 = rng.derive();
    let mut r2 = rng.derive();
    let mut r3 = rng.derive();
    let mut trapdoor = trapdoor_id.map(|id| MaterialPlacer::new(Placer::new(&data.materials, &mut r1), id));
    let mut stair = stair_id.map(|id| MaterialPlacer::new(Placer::new(&data.materials, &mut r2), id));
    let mut slab = slab_id.map(|id| MaterialPlacer::new(Placer::new(&data.materials, &mut r3), id));

    // Per floor, every cell the house fills at that floor or below: nothing
    // goes there (a lower wing's roof). Cells only an upper floor fills (under
    // a jetty) stay open, so a window under the overhang keeps its details.
    let mut inside: Vec<HashSet<Point2D>> = Vec::new();
    for f in 0..floors {
        let mut cells = inside.last().cloned().unwrap_or_default();
        cells.extend(frame.filled_points_at_floor(f));
        inside.push(cells);
    }
    // Cells taken this pass, so two pieces never share one. The family banners
    // hang later, so their cells count as taken from the start.
    let mut taken: HashSet<Point3D> = banner_cells.iter().copied().collect();
    let world = editor.world();
    let clear = walkways(wall_segs, ramps, world);
    let free = |p: Point3D, taken: &HashSet<Point3D>| !taken.contains(&p) && editor.placed_block(p).map_or(true, |b| b.id.is_air());

    let mut pieces = WindowPieces::default();
    for seg in &wall_segs.segments {
        let storey = storeys.get(seg.floor as usize).copied().unwrap_or(Storey::PLAIN);
        let inside = &inside[(seg.floor as usize).min(inside.len() - 1)];
        let cells = segment_cells(seg);
        if cells.len() < 2 {
            continue;
        }
        let along = cells[1] - cells[0];
        let out: Point2D = (-seg.facing).into();
        let out_c = -seg.facing;
        let ground = seg.floor == 0;
        let outside = |i: i32| cells[i as usize] + out;
        // Segment cells holding any opening (doors and windows), as indices.
        let opening_idx: HashSet<i32> = seg.openings.iter().flat_map(|o| (o.offset as i32)..(o.offset + o.width) as i32).collect();
        let wall_at = |i: i32| i >= 0 && (i as usize) < cells.len() && !opening_idx.contains(&i);
        // A cell outside the wall at height y that a piece may fill.
        let ok = |p: Point2D, y: i32, taken: &HashSet<Point3D>| {
            let unclaimed = match world.get_claim(p) {
                // Out of bounds, or someone else's.
                None | Some(BuildClaim::Wall | BuildClaim::Gate | BuildClaim::Structure(_) | BuildClaim::Building(_)) => false,
                Some(BuildClaim::Path(_) | BuildClaim::PathPlanned(_)) => !ground,
                Some(_) => true,
            };
            unclaimed
                && !inside.contains(&p)
                && clear.get(&p).map_or(true, |&top| y > top)
                && world.get_height_at(p).is_some_and(|h| h <= y)
                && free(Point3D::new(p.x, y, p.y), taken)
        };

        // A window whose outside is the house (a lower wing, a jetty) gets nothing.
        let windows = seg
            .openings
            .iter()
            .filter(|o| matches!(o.kind, OpeningKind::Window(_)))
            .filter(|o| !(o.offset..o.offset + o.width).any(|i| inside.contains(&outside(i as i32))))
            .collect();
        for group in window_groups(windows) {
            let span = |o: &Opening| (o.offset as i32, (o.offset + o.width) as i32 - 1);
            let first = span(group[0]).0;
            let last = span(group[group.len() - 1]).1;
            let y0 = seg.base_y + group[0].y_offset as i32;
            let y1 = y0 + group[0].height as i32 - 1;

            // Shutters either side of each window, its height; both or none.
            if let Some(td) = trapdoor.as_mut().filter(|_| storey.shutters) {
                let fits = |i: i32| wall_at(i) && (y0..=y1).all(|y| ok(outside(i), y, &taken));
                let mut sides: Vec<i32> = group.iter().map(|o| span(o)).map(|(a, b)| [a - 1, b + 1]).filter(|s| s.iter().all(|&i| fits(i))).flatten().collect();
                // Neighbours share the one between them.
                sides.dedup();
                // An open trapdoor's leaf lies on the side away from its
                // facing: facing out puts it against the wall.
                let st = state(&[("facing", out_c.to_string()), ("open", "true".into()), ("half", "bottom".into())]);
                for i in sides {
                    for y in y0..=y1 {
                        let at = outside(i).add_y(y);
                        td.place_block(editor, at, BlockForm::Trapdoor, Some(&st), None).await;
                        taken.insert(at);
                    }
                }
            }

            // Under the windows: a flower box on some, else the storey's sill.
            let ys = y0 - 1;
            let mut under = storey.under;
            if storey.box_chance > 0 && rng.percent(storey.box_chance as i32) {
                // Soil one out, the front leaf two out, a leaf at each end.
                let soil: Vec<Point2D> = (first..=last).map(outside).collect();
                let front: Vec<Point2D> = soil.iter().map(|&p| p + out).collect();
                let ends = [(first - 1, cardinal_of(Point2D::new(-along.x, -along.y))), (last + 1, cardinal_of(along))];
                // On the ground floor the box stands on the ground.
                let holds = |p: Point2D| ok(p, ys, &taken) && (!ground || world.get_height_at(p) == Some(ys));
                let fits = soil.iter().chain(&front).all(|&p| holds(p))
                    && soil.iter().all(|&p| ok(p, ys + 1, &taken))
                    && ends.iter().all(|&(i, _)| wall_at(i) && holds(outside(i)));
                if let Some(td) = trapdoor.as_mut().filter(|_| fits) {
                    under = Under::None;
                    let leaves = front.iter().map(|&p| (p, out_c)).chain(ends.iter().map(|&(i, away)| (outside(i), away)));
                    for (p, facing) in leaves {
                        let st = state(&[("facing", facing.to_string()), ("open", "true".into()), ("half", "top".into())]);
                        let at = p.add_y(ys);
                        td.place_block(editor, at, BlockForm::Trapdoor, Some(&st), None).await;
                        taken.insert(at);
                    }
                    // One or two kinds of plant per box, alternating.
                    let list = plants(culture);
                    let a = list[rng.rand_i32_range(0, list.len() as i32) as usize];
                    let b = if rng.percent(50) { a } else { list[rng.rand_i32_range(0, list.len() as i32) as usize] };
                    for (k, &p) in soil.iter().enumerate() {
                        taken.insert(p.add_y(ys));
                        taken.insert(p.add_y(ys + 1));
                        pieces.boxes.push((p.add_y(ys), if k % 2 == 0 { a } else { b }));
                    }
                }
            }
            let sill = match under {
                // On the ground floor a sill reads as a step, or floats.
                _ if ground => None,
                Under::None => None,
                Under::StairSill => stair.as_mut().map(|pl| (pl, BlockForm::Stairs, state(&[("facing", seg.facing.to_string()), ("half", "top".into())]))),
                Under::SlabSill => slab.as_mut().map(|pl| (pl, BlockForm::Slab, state(&[("type", "top".into())]))),
            };
            if let Some((pl, form, st)) = sill {
                // The windows' width, and a cell further each side where wall.
                for i in (first - 1)..=(last + 1) {
                    if (i < first || i > last) && !wall_at(i) {
                        continue;
                    }
                    let p = outside(i);
                    if ok(p, ys, &taken) {
                        pl.place_block(editor, p.add_y(ys), form.clone(), Some(&st), None).await;
                        taken.insert(p.add_y(ys));
                    }
                }
            }

            // A hood over the windows, a cell wider each side.
            if let Some(pl) = stair.as_mut().filter(|_| storey.hood) {
                let yh = y1 + 1;
                let st = state(&[("facing", seg.facing.to_string()), ("half", "bottom".into())]);
                for i in (first - 1).max(0)..=(last + 1).min(cells.len() as i32 - 1) {
                    let p = outside(i);
                    if ok(p, yh, &taken) {
                        pl.place_block(editor, p.add_y(yh), BlockForm::Stairs, Some(&st), None).await;
                        taken.insert(p.add_y(yh));
                    }
                }
            }
        }
    }

    for banner in banner_cells {
        taken.remove(banner);
    }
    pieces.ground_cells = taken.iter().map(|at| (Point2D::new(at.x, at.z), at.y)).filter(|&(p, y)| world.get_height_at(p) == Some(y)).map(|(p, _)| p).collect();
    pieces
}

/// Fill the flower boxes [`place_window_details`] built with soil and plants.
/// Where nobody `tends` them (a ruin, a burnt house) only the beds on the
/// ground keep their soil, bare: upstairs it would hang in the air once the
/// box around it rots or burns away.
pub async fn plant_window_boxes(editor: &crate::editor::Editor, pieces: &WindowPieces, tends: bool) {
    let soil = string_to_block("minecraft:coarse_dirt").expect("soil block");
    for &(at, plant) in &pieces.boxes {
        if !tends && editor.world().get_height_at(Point2D::new(at.x, at.z)) != Some(at.y) {
            continue;
        }
        editor.place_block_forced(&soil, at).await;
        if let Some(b) = string_to_block(plant).filter(|_| tends) {
            editor.place_block_forced(&b, at + Point3D::new(0, 1, 0)).await;
        }
    }
}

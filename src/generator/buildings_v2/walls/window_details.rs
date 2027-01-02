//! Window details: small pieces one block outside a window so it is not just
//! glass flush in the wall plane.
//!
//! - **Shutters**: open trapdoors against the wall either side of the window,
//!   the window's full height, in the palette's wood.
//! - **Sill**: an upside-down stair (or a top slab) under the window, one
//!   block out, one cell wider than the window each side.
//! - **Flower box**: under the window, a block of soil one out with a plant
//!   on it, its front and ends closed by open trapdoors, so the box reads as
//!   a wooden planter from the street.
//! - **Hood**: a stair over the window, one out, sloping down and away from
//!   the wall like a little drip roof.
//!
//! [`WindowDetails`] picks one treatment for every window (to compare them)
//! or `mix`, which rolls a kit per house and varies it per storey and per
//! window from the house's own `window_details` stream.
//!
//! Runs once the openings are in, before weathering. It only fills air
//! outside the house: never a cell of the footprint on any floor (a lower
//! wing's roof, a jetty), never another window or door, and on the ground
//! floor never a road or a cell the terrain fills. The wooden pieces are
//! recorded into the shell so they weather; soil and plants are not.

use serde::{Deserialize, Serialize};

use crate::util::HashSet;

use crate::generator::BuildClaim;
use crate::generator::materials::{MaterialId, MaterialPlacer, MaterialRole, Placer};
use crate::geometry::{Cardinal, Point2D, Point3D};
use crate::minecraft::{string_to_block, BlockForm};

use super::super::frame::Frame;
use super::super::pipeline::BuildCtx;
use super::super::Culture;
use super::segments::{segment_cells, OpeningKind, WallSegments};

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
    Box,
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

/// Soil and plants for the flower boxes, placed by [`plant_window_boxes`]
/// once the shell recording is stopped (they are not walls to weather).
#[derive(Debug, Default)]
pub struct WindowBoxPlants(Vec<(Point3D, &'static str)>);

/// Place window details for every window of the house. `ctx.rng` should be
/// the house's own `window_details` stream. Every block placed here is a
/// shell block; the flower boxes' soil and plants come back to be placed
/// with [`plant_window_boxes`].
pub async fn place_window_details(ctx: &mut BuildCtx<'_>, frame: &Frame, wall_segs: &WallSegments, details: WindowDetails, culture: Culture) -> WindowBoxPlants {
    if details == WindowDetails::Plain {
        return WindowBoxPlants::default();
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
    // Cells taken this pass, so two windows' pieces never share one.
    let mut taken: HashSet<Point3D> = HashSet::default();
    let world = editor.world();
    let ground_ok = |p: Point2D, y: i32| {
        if !world.is_in_bounds_2d(p) {
            return false;
        }
        let road = matches!(world.get_claim(p), Some(BuildClaim::Path(_) | BuildClaim::PathPlanned(_) | BuildClaim::Wall | BuildClaim::Gate | BuildClaim::Structure(_)));
        !road && world.get_height_at(p).map_or(false, |h| h <= y)
    };
    let free = |p: Point3D, taken: &HashSet<Point3D>| !taken.contains(&p) && editor.placed_block(p).map_or(true, |b| b.id.is_air());

    let mut plants_at: Vec<(Point3D, &'static str)> = Vec::new();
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
        // Segment cells holding any opening (doors and windows), as indices.
        let opening_idx: HashSet<i32> = seg.openings.iter().flat_map(|o| (o.offset as i32)..(o.offset + o.width) as i32).collect();
        let wall_at = |i: i32| i >= 0 && (i as usize) < cells.len() && !opening_idx.contains(&i);
        // A cell outside the wall at height y: free, and on the ground floor
        // standing on the house's own ground (no road, no terrain in it).
        let ok = |p: Point2D, y: i32, taken: &HashSet<Point3D>| {
            !inside.contains(&p) && free(Point3D::new(p.x, y, p.y), taken) && (seg.floor > 0 || ground_ok(p, y))
        };

        for o in seg.openings.iter().filter(|o| matches!(o.kind, OpeningKind::Window(_))) {
            let first = o.offset as i32;
            let last = (o.offset + o.width) as i32 - 1;
            let y0 = seg.base_y + o.y_offset as i32;
            let y1 = y0 + o.height as i32 - 1;
            let outside = |i: i32| cells[i as usize] + out;
            // A window whose outside is the house (a lower wing, a jetty) gets nothing.
            if (first..=last).any(|i| inside.contains(&outside(i))) {
                continue;
            }

            // Shutters either side, the window's height.
            if storey.shutters {
                if let Some(td) = trapdoor.as_mut() {
                    for i in [first - 1, last + 1] {
                        if !wall_at(i) {
                            continue;
                        }
                        let p = outside(i);
                        if !(y0..=y1).all(|y| ok(p, y, &taken)) {
                            continue;
                        }
                        // An open trapdoor's leaf lies on the side away from
                        // its facing: facing out puts it against the wall.
                        let st = state(&[("facing", out_c.to_string()), ("open", "true".into()), ("half", "bottom".into())]);
                        for y in y0..=y1 {
                            let at = Point3D::new(p.x, y, p.y);
                            td.place_block(editor, at, BlockForm::Trapdoor, Some(&st), None).await;
                            taken.insert(at);
                        }
                    }
                }
            }

            // Under the window: a flower box on some, else the storey's sill.
            let ys = y0 - 1;
            let under = if storey.box_chance > 0 && rng.percent(storey.box_chance as i32) { Under::Box } else { storey.under };
            match under {
                Under::None => {}
                Under::StairSill | Under::SlabSill => {
                    let (placer, form, st) = match under {
                        Under::StairSill => (stair.as_mut(), BlockForm::Stairs, state(&[("facing", seg.facing.to_string()), ("half", "top".into())])),
                        _ => (slab.as_mut(), BlockForm::Slab, state(&[("type", "top".into())])),
                    };
                    if let Some(pl) = placer {
                        // The window's width, and a cell further each side where wall.
                        for i in (first - 1)..=(last + 1) {
                            if (i < first || i > last) && !wall_at(i) {
                                continue;
                            }
                            let p = outside(i);
                            // A sill standing on the ground reads as a step: skip it.
                            let on_ground = seg.floor == 0 && world.get_height_at(p).is_some_and(|h| h >= ys);
                            if !on_ground && ok(p, ys, &taken) {
                                let at = Point3D::new(p.x, ys, p.y);
                                pl.place_block(editor, at, form.clone(), Some(&st), None).await;
                                taken.insert(at);
                            }
                        }
                    }
                }
                Under::Box => {
                    let Some(td) = trapdoor.as_mut() else { continue };
                    // Soil one out, the front leaf two out, a leaf at each end.
                    let soil: Vec<Point2D> = (first..=last).map(outside).collect();
                    let front: Vec<Point2D> = soil.iter().map(|&p| p + out).collect();
                    let ends = [(first - 1, cardinal_of(Point2D::new(-along.x, -along.y))), (last + 1, cardinal_of(along))];
                    let fits = soil.iter().chain(&front).all(|&p| ok(p, ys, &taken))
                        && soil.iter().all(|&p| free(Point3D::new(p.x, ys + 1, p.y), &taken))
                        && ends.iter().all(|&(i, _)| wall_at(i) && ok(outside(i), ys, &taken));
                    if !fits {
                        continue;
                    }
                    let front_st = state(&[("facing", out_c.to_string()), ("open", "true".into()), ("half", "top".into())]);
                    for &p in &front {
                        let at = Point3D::new(p.x, ys, p.y);
                        td.place_block(editor, at, BlockForm::Trapdoor, Some(&front_st), None).await;
                        taken.insert(at);
                    }
                    for &(i, away) in &ends {
                        let st = state(&[("facing", away.to_string()), ("open", "true".into()), ("half", "top".into())]);
                        let p = outside(i);
                        let at = Point3D::new(p.x, ys, p.y);
                        td.place_block(editor, at, BlockForm::Trapdoor, Some(&st), None).await;
                        taken.insert(at);
                    }
                    // One or two kinds of plant per box, alternating.
                    let list = plants(culture);
                    let a = list[rng.rand_i32_range(0, list.len() as i32) as usize];
                    let b = if rng.percent(50) { a } else { list[rng.rand_i32_range(0, list.len() as i32) as usize] };
                    for (k, &p) in soil.iter().enumerate() {
                        let at = Point3D::new(p.x, ys, p.y);
                        taken.insert(at);
                        taken.insert(at + Point3D::new(0, 1, 0));
                        plants_at.push((at, if k % 2 == 0 { a } else { b }));
                    }
                }
            }

            // A hood over the window, a cell wider each side.
            if storey.hood {
                if let Some(pl) = stair.as_mut() {
                    let yh = y1 + 1;
                    let st = state(&[("facing", seg.facing.to_string()), ("half", "bottom".into())]);
                    for i in (first - 1)..=(last + 1) {
                        if !(0..cells.len() as i32).contains(&i) {
                            continue;
                        }
                        let p = outside(i);
                        if ok(p, yh, &taken) {
                            let at = Point3D::new(p.x, yh, p.y);
                            pl.place_block(editor, at, BlockForm::Stairs, Some(&st), None).await;
                            taken.insert(at);
                        }
                    }
                }
            }
        }
    }

    WindowBoxPlants(plants_at)
}

/// Fill the flower boxes [`place_window_details`] built.
pub async fn plant_window_boxes(editor: &crate::editor::Editor, plants: WindowBoxPlants) {
    let soil = string_to_block("minecraft:coarse_dirt").expect("soil block");
    for (at, plant) in plants.0 {
        editor.place_block_forced(&soil, at).await;
        if let Some(b) = string_to_block(plant) {
            editor.place_block_forced(&b, at + Point3D::new(0, 1, 0)).await;
        }
    }
}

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
//!   the wall like a little drip roof; on Japanese houses in the roof's
//!   tiles, a small pent eave (hisashi).
//! - **Screen**: a lattice of fences one out over the whole window, capped
//!   by a slab (or the hood) and standing on a sill: a mashrabiya on desert
//!   houses, a koshi grille on Japanese ones (in the second wood, so it
//!   stands apart from the window's own fence lattice).
//! - **Surround**: stone jambs either side, a lintel over and a slab sill
//!   under, one out, so the window reads as set deep into a thick wall.
//! - **Awning**: a wall banner in the town colour hung over the top of the
//!   window, a cloth shade.
//! - **Blind**: a bamboo trapdoor over the window's top row, a half-rolled
//!   reed blind (sudare).
//! - **Pots**: a potted plant on each end of the sill.
//!
//! [`WindowDetails`] picks one treatment for every window (to compare them)
//! or `mix`, which rolls a kit per house and varies it per storey and per
//! window from the house's own `window_details` stream. Each culture has its
//! own `mix`: medieval shutters, sills, boxes and hoods; desert only light
//! pieces (potted plants and sills; surrounds, mashrabiyas and awnings wait
//! for deeper desert walls and are pinned by a spec); Japanese koshi,
//! hisashi and bonsai pots.
//!
//! Runs once the openings are in, before weathering. It only fills air
//! outside the house: never a cell of the footprint on any floor (a lower
//! wing's roof, a jetty), never another window or door, and on the ground
//! floor never a road or a cell the terrain fills. The wooden pieces are
//! recorded into the shell so they weather; soil, plants, pots, banners and
//! blinds are not.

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
    /// A fence lattice over every window, capped, on a sill.
    Screens,
    /// Stone jambs, lintel and sill round every window.
    Surrounds,
    /// A town-colour banner over every window, on a slab sill.
    Awnings,
    /// A bamboo blind over every window's top row.
    Blinds,
    /// A sill with a potted plant at each end under every window.
    Pots,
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
    screen: bool,
    surround: bool,
    awning: bool,
    blind: bool,
    pots: bool,
}

impl Storey {
    const PLAIN: Storey = Storey {
        shutters: false,
        under: Under::None,
        box_chance: 0,
        hood: false,
        screen: false,
        surround: false,
        awning: false,
        blind: false,
        pots: false,
    };
}

/// Potted plants for a culture's sills.
fn pot_plants(culture: Culture) -> &'static [&'static str] {
    match culture {
        Culture::Medieval => &["minecraft:potted_red_tulip", "minecraft:potted_poppy", "minecraft:potted_fern"],
        Culture::Desert => &["minecraft:potted_cactus", "minecraft:potted_cactus", "minecraft:potted_dead_bush", "minecraft:potted_red_tulip"],
        Culture::Japanese => &["minecraft:potted_azalea_bush", "minecraft:potted_flowering_azalea_bush", "minecraft:potted_bamboo", "minecraft:potted_fern"],
    }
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
fn plan(details: WindowDetails, culture: Culture, floors: u32, rng: &mut crate::noise::RNG) -> Vec<Storey> {
    let all = |s: Storey| vec![s; floors as usize];
    match details {
        WindowDetails::Plain => all(Storey::PLAIN),
        WindowDetails::Shutters => all(Storey { shutters: true, ..Storey::PLAIN }),
        WindowDetails::Sills => all(Storey { under: Under::StairSill, ..Storey::PLAIN }),
        WindowDetails::FlowerBoxes => all(Storey { box_chance: 100, ..Storey::PLAIN }),
        WindowDetails::Hoods => all(Storey { hood: true, ..Storey::PLAIN }),
        // Japanese koshi take a tiled eave for their cap.
        WindowDetails::Screens => all(Storey { screen: true, under: Under::SlabSill, hood: culture == Culture::Japanese, ..Storey::PLAIN }),
        WindowDetails::Surrounds => all(Storey { surround: true, under: Under::SlabSill, ..Storey::PLAIN }),
        WindowDetails::Awnings => all(Storey { awning: true, under: Under::SlabSill, ..Storey::PLAIN }),
        WindowDetails::Blinds => all(Storey { blind: true, ..Storey::PLAIN }),
        WindowDetails::Pots => all(Storey { under: Under::SlabSill, pots: true, ..Storey::PLAIN }),
        WindowDetails::Mix if culture == Culture::Desert => desert_mix(floors, rng),
        WindowDetails::Mix if culture == Culture::Japanese => japanese_mix(floors, rng),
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

/// Desert `mix`: kept light until desert walls have depth of their own
/// (piers, thick reveals), so the heavier pieces (surrounds, mashrabiya
/// screens, awnings) stay out of it and only come when a spec pins them.
/// About half the houses stay plain; the rest get potted plants (on the
/// ground by the ground-floor windows, on slab sills above) or bare sills.
fn desert_mix(floors: u32, rng: &mut crate::noise::RNG) -> Vec<Storey> {
    let main = rng.rand_i32_range(0, 100);
    let sill = Storey { under: Under::SlabSill, ..Storey::PLAIN };
    let kit = match main {
        0..=49 => Storey::PLAIN,
        50..=79 => Storey { pots: true, ..sill },
        _ => sill,
    };
    vec![kit; floors as usize]
}

/// Japanese `mix`: the ground floor takes the piece; the upper storeys,
/// under the deep eaves, stay bare. Blinds are left out: over a shoji's
/// paper they read as a second, busier panel.
fn japanese_mix(floors: u32, rng: &mut crate::noise::RNG) -> Vec<Storey> {
    let main = rng.rand_i32_range(0, 100);
    let ground = match main {
        // Koshi grilles under a tiled eave.
        0..=34 => Storey { screen: true, under: Under::SlabSill, hood: true, ..Storey::PLAIN },
        // A tiled eave (hisashi).
        35..=59 => Storey { hood: true, ..Storey::PLAIN },
        // Bonsai pots, on a sill (or the ground) under a tiled eave.
        60..=79 => Storey { hood: true, under: Under::SlabSill, pots: true, ..Storey::PLAIN },
        // Bonsai pots alone.
        _ => Storey { under: Under::SlabSill, pots: true, ..Storey::PLAIN },
    };
    (0..floors).map(|f| if f == 0 { ground } else { Storey::PLAIN }).collect()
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

/// Blocks placed by [`plant_window_boxes`] once the shell recording is
/// stopped (they are not walls to weather): the flower boxes' soil and
/// plants, pots, awning banners and bamboo blinds, in order.
#[derive(Debug, Default)]
pub struct WindowBoxPlants(Vec<(Point3D, String)>);

/// Place window details for every window of the house. `ctx.rng` should be
/// the house's own `window_details` stream. Every block placed here is a
/// shell block; the flower boxes' soil and plants come back to be placed
/// with [`plant_window_boxes`].
pub async fn place_window_details(ctx: &mut BuildCtx<'_>, frame: &Frame, wall_segs: &WallSegments, details: WindowDetails, culture: Culture) -> WindowBoxPlants {
    if details == WindowDetails::Plain {
        return WindowBoxPlants::default();
    }
    let floors = frame.max_floors().max(1);
    let storeys = plan(details, culture, floors, &mut *ctx.rng);
    let mut rng = ctx.rng.derive();
    // The newer pieces' placers on a stream of their own, so adding them
    // left the medieval kit's rolls unchanged.
    let mut extra = ctx.rng.derive();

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
    // Japanese hoods are little tiled eaves in the roof's material; other
    // cultures' hoods share the sills' stair placer.
    let hood_id = match culture {
        Culture::Japanese => material_with(ctx, &[MaterialRole::PrimaryRoof, MaterialRole::SecondaryRoof], BlockForm::Stairs),
        _ => None,
    };
    // Koshi in the second wood, to stand apart from the window's own fence
    // lattice in the first. Mashrabiyas are dark wood whatever the palette:
    // the desert palettes' pale birch vanishes against sandstone.
    let screen_roles: &[MaterialRole] = match culture {
        Culture::Japanese => &[MaterialRole::SecondaryWood, MaterialRole::PrimaryWood],
        _ => &wood_roles,
    };
    let dark_wood = MaterialId::new("dark_oak_planks".to_string());
    let fence_id = Some(dark_wood)
        .filter(|m| culture == Culture::Desert && ctx.data.materials.get(m).is_some_and(|mat| mat.has_form(&BlockForm::Fence)))
        .or_else(|| material_with(ctx, screen_roles, BlockForm::Fence));
    let stone_id = material_with(ctx, &[MaterialRole::SecondaryStone, MaterialRole::PrimaryStone], BlockForm::Block);
    let banner = format!("minecraft:{}_wall_banner", { let c: String = ctx.palette.primary_color.unwrap_or(crate::minecraft::Color::White).into(); c });

    let editor = &*ctx.editor;
    let data = ctx.data;
    let mut r1 = rng.derive();
    let mut r2 = rng.derive();
    let mut r3 = rng.derive();
    let mut r4 = extra.derive();
    let mut r5 = extra.derive();
    let mut r6 = extra.derive();
    let mut hood = hood_id.map(|id| MaterialPlacer::new(Placer::new(&data.materials, &mut r4), id));
    let mut fence = fence_id.map(|id| MaterialPlacer::new(Placer::new(&data.materials, &mut r5), id));
    let mut stone = stone_id.map(|id| MaterialPlacer::new(Placer::new(&data.materials, &mut r6), id));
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

    let mut plants_at: Vec<(Point3D, String)> = Vec::new();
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

            // Stone jambs either side, the window's height, and a lintel
            // over, a cell wider each side.
            if storey.surround {
                if let Some(pl) = stone.as_mut() {
                    for i in [first - 1, last + 1] {
                        let p = outside(i);
                        if !wall_at(i) || !(y0..=y1).all(|y| ok(p, y, &taken)) {
                            continue;
                        }
                        for y in y0..=y1 {
                            let at = Point3D::new(p.x, y, p.y);
                            pl.place_block(editor, at, BlockForm::Block, None, None).await;
                            taken.insert(at);
                        }
                    }
                    for i in (first - 1)..=(last + 1) {
                        let p = outside(i);
                        if (0..cells.len() as i32).contains(&i) && ok(p, y1 + 1, &taken) {
                            let at = Point3D::new(p.x, y1 + 1, p.y);
                            pl.place_block(editor, at, BlockForm::Block, None, None).await;
                            taken.insert(at);
                        }
                    }
                }
            }

            // A fence lattice over the whole window and a cell of wall each
            // side (so even a one-wide window's fences join into a lattice),
            // capped by a slab unless the hood caps it.
            if storey.screen {
                if let Some(fc) = fence.as_mut() {
                    let (a, b) = (first - i32::from(wall_at(first - 1)), last + i32::from(wall_at(last + 1)));
                    let fits = (a..=b).all(|i| (y0..=y1).all(|y| ok(outside(i), y, &taken)));
                    if fits {
                        for i in a..=b {
                            let p = outside(i);
                            for y in y0..=y1 {
                                let at = Point3D::new(p.x, y, p.y);
                                fc.place_block(editor, at, BlockForm::Fence, None, None).await;
                                taken.insert(at);
                            }
                        }
                        if !storey.hood {
                            if let Some(pl) = slab.as_mut() {
                                let st = state(&[("type", "bottom".into())]);
                                for i in a..=b {
                                    let p = outside(i);
                                    if ok(p, y1 + 1, &taken) {
                                        let at = Point3D::new(p.x, y1 + 1, p.y);
                                        pl.place_block(editor, at, BlockForm::Slab, Some(&st), None).await;
                                        taken.insert(at);
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // A bamboo blind over the top row, unless something is already there.
            if storey.blind && o.height >= 2 {
                for i in first..=last {
                    let p = outside(i);
                    if ok(p, y1, &taken) {
                        let at = Point3D::new(p.x, y1, p.y);
                        taken.insert(at);
                        plants_at.push((at, format!("minecraft:bamboo_trapdoor[facing={},open=true,half=top]", out_c.to_string())));
                    }
                }
            }

            // A cloth awning: a banner hung from the wall over the window. It
            // hangs two rows, so a one-high window would vanish behind it.
            if storey.awning && o.height >= 2 {
                for i in first..=last {
                    let p = outside(i);
                    if ok(p, y1 + 1, &taken) && ok(p, y1, &taken) {
                        let at = Point3D::new(p.x, y1 + 1, p.y);
                        taken.insert(at);
                        taken.insert(Point3D::new(p.x, y1, p.y));
                        plants_at.push((at, format!("{banner}[facing={}]", out_c.to_string())));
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
                        // The window's width, and a cell further each side
                        // where wall (and no jamb stands there).
                        for i in (first - 1)..=(last + 1) {
                            let end = i < first || i > last;
                            if end && !wall_at(i) {
                                continue;
                            }
                            let p = outside(i);
                            // A sill standing on the ground reads as a step: skip it.
                            let on_ground = seg.floor == 0 && world.get_height_at(p).is_some_and(|h| h >= ys);
                            // The pots then stand on the ground either side.
                            if on_ground && storey.pots && end && world.get_height_at(p) == Some(ys) && ok(p, ys, &taken) {
                                let at = Point3D::new(p.x, ys, p.y);
                                let list = pot_plants(culture);
                                taken.insert(at);
                                plants_at.push((at, list[rng.rand_i32_range(0, list.len() as i32) as usize].to_string()));
                            }
                            if !on_ground && ok(p, ys, &taken) {
                                let at = Point3D::new(p.x, ys, p.y);
                                pl.place_block(editor, at, form.clone(), Some(&st), None).await;
                                taken.insert(at);
                                // A pot on each end of the sill.
                                let above = at + Point3D::new(0, 1, 0);
                                if storey.pots && end && ok(p, ys + 1, &taken) {
                                    let list = pot_plants(culture);
                                    taken.insert(above);
                                    plants_at.push((above, list[rng.rand_i32_range(0, list.len() as i32) as usize].to_string()));
                                }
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
                        plants_at.push((at, "minecraft:coarse_dirt".to_string()));
                        plants_at.push((at + Point3D::new(0, 1, 0), (if k % 2 == 0 { a } else { b }).to_string()));
                    }
                }
            }

            // A hood over the window, a cell wider each side.
            if storey.hood {
                if let Some(pl) = hood.as_mut().or(stair.as_mut()) {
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

/// Place the soil, plants, pots, banners and blinds [`place_window_details`]
/// left out of the shell.
pub async fn plant_window_boxes(editor: &crate::editor::Editor, plants: WindowBoxPlants) {
    for (at, block) in plants.0 {
        if let Some(b) = string_to_block(&block) {
            editor.place_block_forced(&b, at).await;
        }
    }
}

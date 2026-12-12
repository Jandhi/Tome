//! Furnishing for a town house's own back garden (see
//! `city_houses::plots`): a plot behind the house with a gate to the street or
//! open ground and a winding path to it from the back door. Each culture has
//! its own gardens: medieval ones are fenced cottage gardens (vegetable garden,
//! flowers, orchard or work yard) on lawn patched with worn earth and moss;
//! desert ones are walled courtyards with palms and pots; Japanese ones sit
//! behind bamboo fences as raked-gravel, pond or moss gardens (or a vegetable
//! plot), with stepping stones and stone lanterns. Any garden may instead be
//! walled and closed (see `courtyard_wall`). About one garden in four also
//! gets a rare feature from its culture's list: a well, a scarecrow, a
//! fountain, a little shrine and so on (`set_pieces`), built from the
//! house's palette.

use crate::util::{HashMap, HashSet};

use crate::editor::Editor;
use crate::generator::buildings::BuildingID;
use crate::generator::BuildClaim;
use crate::geometry::{square_in, Point2D, Point3D, CARDINALS_2D};
use crate::noise::{hash01, value_noise, RNG};
use crate::generator::paths::cheapest_route;
use crate::generator::terrain::{carve_pond, generate_tree, wood_palette, PondSize, Tree};

use super::props::{cardinal_facing, is_path, put, put_forced};
use super::set_pieces::{self, Kit};
use super::garden_style::{BlockRef, GardenStyle};
use super::theme::Theme;
use serde_derive::Deserialize;

/// What a garden is laid out as (named in `data/gardens/*.yaml` in snake_case).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GardenLayout {
    /// Two-row vegetable beds between paths, a vegetable to each bed;
    /// pumpkins and melons as a stem row with the fruit beside it.
    Vegetable,
    Flowers,
    Orchard,
    WorkYard,
    /// Desert: a walled courtyard with palms, pots and a bench.
    Courtyard,
    /// Japanese: raked gravel with set rocks, clipped shrubs and a stone lantern.
    Zen,
    /// Japanese: a pond with lily pads under a tree, rocks on its rim.
    Pond,
    /// Japanese: moss and ferns, clipped shrubs, a bamboo clump.
    Moss,
    /// A ruin's garden gone wild (never rolled; the town asks for it): no
    /// props, lantern or set piece, the beds tall grass, ferns and bushes,
    /// now and then a self-sown tree. Fence, gate and path stay.
    Overgrown,
    /// A burnt house's garden (never rolled; the town asks for it): no props,
    /// lantern, set piece, tree or tufts; the ground burnt to coarse dirt and
    /// gravel with the odd dead bush. Fence, gate and path stay.
    Scorched,
}

/// Furnish garden `me` in place. `cells` are its cells, `building` the id of
/// the house it belongs to, `into` the unit step away from the road, `gates` the side-gap
/// cells on the road, `doors` where the house's doors let out (a path runs
/// from the one in the garden to the gate), `owners` maps every garden cell in
/// town to its garden, `fences` is every garden's fence posts (`plan_fences`).
/// `style` is the culture's garden style (`data/gardens/<culture>.yaml`);
/// `kit` holds the house's palette, which garden features take their blocks
/// from. `layout` pins the layout; `None` rolls one from the style's. `walled`
/// makes it a closed walled garden (see [`roll_walled`]); `walls` is every
/// fence cell in town built as wall instead ([`plots::plan_walls`]: a walled
/// garden's own line and any fence it shares with one), so where a wall and a
/// fence would meet on one line the wall wins. Returns the layout, the rare
/// feature built (if any), whether it was walled, and the cells its wall
/// placed (build-area local; empty without one), for the town's weathering.
///
/// [`plots::plan_walls`]: crate::generator::city_houses::plots::plan_walls
#[allow(clippy::too_many_arguments)]
pub async fn furnish_garden(
    editor: &Editor,
    _me: usize,
    cells: &[Point2D],
    building: BuildingID,
    into: Point2D,
    gates: &[Point2D],
    doors: &[Point2D],
    owners: &HashMap<Point2D, usize>,
    fences: &HashSet<Point2D>,
    theme: &Theme,
    style: &GardenStyle,
    kit: &Kit<'_>,
    layout: Option<GardenLayout>,
    walled: bool,
    walls: &HashSet<Point2D>,
    rng: &mut RNG,
) -> (GardenLayout, Option<String>, bool, Vec<Point3D>) {
    // A scarecrow guards the culture's own crops.
    let kit = &kit.with_crops(&style.crops);
    let world = editor.world();
    let set: HashSet<Point2D> = cells.iter().copied().collect();
    let height_at = |c: Point2D| world.get_ocean_floor_height_at(c);
    // The house's own wall: claimed under its id but not part of the garden
    // (garden cells carry the same claim).
    let own_wall = |c: Point2D| !set.contains(&c) && world.get_claim(c) == Some(BuildClaim::Building(building));
    let gate_set: HashSet<Point2D> = gates.iter().copied().collect();
    // This garden's noise: patches in the lawn, the wander of its path.
    let salt = rng.next_i64() as u32;

    // Fence: this garden's share of the town's fence plan (`plan_fences`).
    let fence: Vec<Point2D> = cells.iter().copied().filter(|c| fences.contains(c)).collect();
    let fence_set: HashSet<Point2D> = fence.iter().copied().collect();

    // Cells inside the fence, and the strip of them against the house.
    let inner: Vec<Point2D> = cells.iter().copied().filter(|c| !fence_set.contains(c)).collect();
    let inner_set: HashSet<Point2D> = inner.iter().copied().collect();
    let by_house: Vec<Point2D> = inner
        .iter()
        .copied()
        .filter(|&c| CARDINALS_2D.iter().any(|d| own_wall(c + *d)))
        .collect();

    // Steps from the house wall (0 = the row against it), through the garden.
    let mut from_wall: HashMap<Point2D, i32> = HashMap::default();
    let mut queue: std::collections::VecDeque<Point2D> = by_house.iter().copied().collect();
    for &c in &by_house {
        from_wall.insert(c, 0);
    }
    while let Some(c) = queue.pop_front() {
        let d = from_wall[&c];
        for dir in CARDINALS_2D {
            let n = c + dir;
            if set.contains(&n) && !from_wall.contains_key(&n) {
                from_wall.insert(n, d + 1);
                queue.push_back(n);
            }
        }
    }
    // A strip with no more than one row between the wall row and the fence
    // has no room for beds: it is a back yard, whatever was asked for.
    let shallow = inner.iter().all(|c| from_wall.get(c).is_some_and(|&d| d <= 1));

    let layout = if shallow {
        GardenLayout::WorkYard
    } else if let Some(l) = layout {
        l
    } else if style.layouts.len() == 1 {
        style.layouts[0].layout
    } else {
        // Weighted, in the style's order.
        let total: i32 = style.layouts.iter().map(|w| w.weight).sum();
        let mut roll = rng.rand_i32_range(0, total.max(1));
        let mut pick = style.layouts[style.layouts.len() - 1].layout;
        for w in &style.layouts {
            if roll < w.weight {
                pick = w.layout;
                break;
            }
            roll -= w.weight;
        }
        pick
    };

    // The gate: on a straight run of fence, to the street first, else to open
    // public ground, never into another garden; nearest the middle of the garden.
    let centre = {
        let n = cells.len().max(1) as i32;
        let s = cells.iter().fold(Point2D::new(0, 0), |a, c| a + *c);
        Point2D::new(s.x / n, s.y / n)
    };
    let mut gate: Option<(i32, i32, Point2D, Point2D)> = None; // (priority, distance, cell, outward)
    for &c in fence.iter().filter(|c| !walls.contains(c)) {
        let f = |dx: i32, dz: i32| {
            let n = c + Point2D::new(dx, dz);
            fence_set.contains(&n) && !walls.contains(&n)
        };
        let straight = (f(1, 0) && f(-1, 0)) || (f(0, 1) && f(0, -1));
        for d in CARDINALS_2D {
            let (out, inside) = (c + d, c - d);
            if set.contains(&out) || own_wall(out) || owners.contains_key(&out) || !inner_set.contains(&inside) {
                continue;
            }
            let claim = world.get_claim(out);
            let priority = if gate_set.contains(&c) && is_path(claim.as_ref()) {
                0
            } else if !straight {
                continue;
            } else if is_path(claim.as_ref()) {
                1
            } else if matches!(claim, Some(BuildClaim::None | BuildClaim::Nature)) {
                2
            } else {
                continue;
            };
            let dist = (c.x - centre.x).abs() + (c.y - centre.y).abs();
            if gate.map_or(true, |(p, dd, _, _)| (priority, dist) < (p, dd)) {
                gate = Some((priority, dist, c, d));
            }
        }
    }

    // A walled garden is closed: the house is the only way in.
    if walled {
        gate = None;
    }

    // A trodden path from the back door to the gate, wandering on the noise;
    // a big garden routes it past a waypoint off to one side.
    let starts: Vec<Point2D> = inner
        .iter()
        .copied()
        .filter(|c| doors.contains(c) || CARDINALS_2D.iter().any(|d| doors.contains(&(*c + *d))))
        .collect();
    let mut path: HashSet<Point2D> = HashSet::default();
    if let (Some((_, _, g, _)), false) = (gate, starts.is_empty()) {
        let walk: HashSet<Point2D> = inner_set.iter().copied().chain(std::iter::once(g)).collect();
        let cost = |c: Point2D| 10 + (40.0 * value_noise(c, 2, salt ^ 0x51)) as u32;
        let mut legs: Vec<Point2D> = Vec::new();
        if inner.len() >= 50 {
            let deepest = from_wall.values().copied().max().unwrap_or(0);
            let start_col = starts[0].x * into.y.abs() + starts[0].y * into.x.abs();
            let mut wps: Vec<Point2D> = inner
                .iter()
                .copied()
                .filter(|c| {
                    let d = from_wall.get(c).copied().unwrap_or(0);
                    let col = c.x * into.y.abs() + c.y * into.x.abs();
                    d * 3 >= deepest && d * 3 <= deepest * 2 && (col - start_col).abs() >= 3
                })
                .collect();
            wps.sort_by_key(|c| (c.x, c.y));
            if !wps.is_empty() {
                legs.push(wps[rng.rand_i32_range(0, wps.len() as i32) as usize]);
            }
        }
        legs.push(g);
        let mut from: Vec<Point2D> = starts.clone();
        for target in legs {
            match cheapest_route(&from, target, &walk, &cost) {
                Some(leg) => {
                    path.extend(leg.iter().copied());
                    from = vec![target];
                }
                None => break,
            }
        }
        path.remove(&g);
    }
    // Kept clear: the path and the ground right outside the door.
    let clear: HashSet<Point2D> = path.iter().copied().chain(starts.iter().copied()).collect();

    // Ground: the theme's soil in soft patches; a yard worn to bare earth near
    // the house, where people walk; the path trodden in.
    for &c in cells {
        let Some(h) = height_at(c) else { continue; };
        let near = from_wall.get(&c).is_some_and(|&d| d <= 2);
        let soil = if path.contains(&c) {
            // One block, or two laid alternately (stepping stones).
            let i = if style.path.len() >= 2 { (c.x + c.y).rem_euclid(2) as usize } else { 0 };
            style.path.get(i).map_or(theme.ground, |b| b.as_str())
        } else if layout == GardenLayout::WorkYard && near && !style.yard_wear.is_empty() {
            GardenStyle::patch(&style.yard_wear, c, salt).unwrap_or(theme.ground)
        } else {
            GardenStyle::patch(&style.lawn, c, salt).unwrap_or(theme.ground)
        };
        put_forced(editor, c.x, h - 1, c.y, soil).await;
    }

    // The boundary: a wall (`courtyard_wall`), or a cottage or bamboo fence
    // with its gate and sometimes a lantern on a corner.
    let wall_part: Vec<Point2D> = fence.iter().copied().filter(|c| walls.contains(c)).collect();
    // The cells the wall placed, handed back for the town's weathering pass.
    editor.start_recording();
    courtyard_wall(editor, &wall_part, walls, &inner_set, style, kit, salt, rng).await;
    let wall_cells = editor.stop_recording();
    let post = style.fence.post.resolve(kit, rng);
    let gate_block = style.fence.gate.resolve(kit, rng);
    let mut lantern_done = style.fence.corner_lantern_chance.map_or(true, |p| !rng.percent(p)) || matches!(layout, GardenLayout::Overgrown | GardenLayout::Scorched);
    for &c in fence.iter().filter(|c| !walls.contains(c)) {
        let Some(h) = height_at(c) else { continue; };
        if let Some((_, _, g, d)) = gate {
            if c == g {
                put(editor, c.x, h, c.y, &format!("{gate_block}[facing={}]", cardinal_facing(d))).await;
                continue;
            }
        }
        put(editor, c.x, h, c.y, &post).await;
        if !lantern_done {
            let f = |dx: i32, dz: i32| fence_set.contains(&(c + Point2D::new(dx, dz)));
            let corner = (f(1, 0) || f(-1, 0)) && (f(0, 1) || f(0, -1));
            if corner {
                editor.place_block(&"minecraft:lantern".into(), Point3D::new(c.x, h + 1, c.y)).await;
                lantern_done = true;
            }
        }
    }

    // Cells with something standing on them, so the lawn tufts go elsewhere.
    let mut occupied: HashSet<Point2D> = HashSet::default();

    // Props against the house wall: a barrel, a water butt, a composter.
    let mut wall_spots: Vec<Point2D> = by_house.iter().copied().filter(|c| !clear.contains(c)).collect();
    rng.shuffle(&mut wall_spots);
    let props = if matches!(layout, GardenLayout::Overgrown | GardenLayout::Scorched) { 0 } else { (cells.len() / 10).clamp(1, 3) };
    let mut placed: Vec<Point2D> = Vec::new();
    for c in wall_spots {
        if placed.len() >= props {
            break;
        }
        if placed.iter().any(|p| (p.x - c.x).abs() + (p.y - c.y).abs() < 2) {
            continue;
        }
        let Some(h) = height_at(c) else { continue; };
        let prop = if layout == GardenLayout::WorkYard && placed.is_empty() {
            "woodpile"
        } else {
            rng.choose(&style.wall_props).as_str()
        };
        if prop == "woodpile" {
            let axis = if into.x != 0 { "z" } else { "x" };
            let log = format!("minecraft:{}_log[axis={axis}]", theme.wood);
            put(editor, c.x, h, c.y, &log).await;
            put(editor, c.x, h + 1, c.y, &log).await;
        } else {
            put(editor, c.x, h, c.y, prop).await;
        }
        occupied.insert(c);
        placed.push(c);
    }

    // The bed: the cells inside the fence, off the house wall and the path.
    let mut bed: Vec<Point2D> = inner
        .iter()
        .copied()
        .filter(|c| !occupied.contains(c) && !by_house.contains(c) && !clear.contains(c))
        .collect();

    // Now and then a rare feature, on a clear patch of bed off the wall.
    let mut special = None;
    if !matches!(layout, GardenLayout::WorkYard | GardenLayout::Overgrown | GardenLayout::Scorched) && !style.specials.is_empty() && rng.percent(style.special_chance) {
        let name = rng.choose(&style.specials).clone();
        let r = set_pieces::radius(&name).unwrap_or(1);
        let bed_set: HashSet<Point2D> = bed.iter().copied().collect();
        let mut spots: Vec<Point2D> = bed
            .iter()
            .copied()
            .filter(|&c| from_wall.get(&c).is_some_and(|&d| d >= 2) && square_in(&bed_set, c, r))
            .collect();
        spots.sort_by_key(|c| (c.x, c.y));
        if !spots.is_empty() {
            let c = spots[rng.rand_i32_range(0, spots.len() as i32) as usize];
            if let Some(h) = height_at(c) {
                set_pieces::build(editor, &name, c, h, -into, kit, rng).await;
                special = Some(name);
                // Its patch, and a ring of lawn round it.
                bed.retain(|b| (b.x - c.x).abs().max((b.y - c.y).abs()) > r + 1);
                for dx in -r..=r {
                    for dz in -r..=r {
                        occupied.insert(c + Point2D::new(dx, dz));
                    }
                }
            }
        }
    }

    // Room for a full-size tree: four steps from the wall, so the crown clears
    // the eaves, with bed all round the trunk and garden under the whole crown.
    let bed_set: HashSet<Point2D> = bed.iter().copied().collect();
    let roomy = |c: Point2D| {
        from_wall.get(&c).is_some_and(|&d| d >= 4)
            && (-2i32..=2).all(|dx| (-2i32..=2).all(|dz| {
                let n = c + Point2D::new(dx, dz);
                if dx.abs() <= 1 && dz.abs() <= 1 { bed_set.contains(&n) } else { set.contains(&n) }
            }))
    };
    let mut roomy_spots: Vec<Point2D> = bed.iter().copied().filter(|&c| roomy(c)).collect();
    rng.shuffle(&mut roomy_spots);
    // Back of the garden first.
    roomy_spots.sort_by_key(|c| std::cmp::Reverse(from_wall.get(c).copied().unwrap_or(0)));
    let near = |a: Point2D, b: Point2D, r: i32| (a.x - b.x).abs().max((a.y - b.y).abs()) <= r;
    let mut big_trees: Vec<Point2D> = Vec::new();
    let trees_here = match layout {
        GardenLayout::Courtyard | GardenLayout::Scorched => false,
        GardenLayout::Zen => rng.percent(50),
        _ => style.trees.shade_trees,
    };
    if trees_here {
        let (want, spacing) = match layout {
            GardenLayout::Orchard => (usize::MAX, 5),
            // One tree, and one more per 70 cells of bed, well apart.
            GardenLayout::Pond | GardenLayout::Moss | GardenLayout::Zen => ((bed.len() / 70).clamp(1, 3), 7),
            // A self-sown tree, half the time.
            GardenLayout::Overgrown => (usize::from(rng.percent(50)), 7),
            // Elsewhere a shade tree at the back: always in a big garden (an
            // empty lawn otherwise), sometimes in a smaller one, and another
            // per 150 cells.
            _ => (if bed.len() > 60 || rng.percent(40) { (1 + bed.len() / 150).min(3) } else { 0 }, 7),
        };
        for &c in &roomy_spots {
            if big_trees.len() >= want {
                break;
            }
            if big_trees.iter().any(|&t| near(t, c, spacing - 1)) {
                continue;
            }
            let Some(h) = height_at(c) else { continue; };
            if let Some(soil) = &style.trees.soil {
                put_forced(editor, c.x, h - 1, c.y, soil).await;
            }
            let tree = if layout == GardenLayout::Moss { Tree::AzaleaShade } else { pick_tree(&style.trees.shade, rng) };
            generate_tree(tree, editor, Point3D::new(c.x, h, c.y), rng, &wood_palette(&style.trees.wood)).await;
            big_trees.push(c);
        }
        // Nothing grows right under the trunk.
        bed.retain(|&c| !big_trees.iter().any(|&t| near(t, c, 1)));
        for &t in &big_trees {
            occupied.insert(t);
        }
    }
    // Columns run away from the house: `col` counts across the plot.
    let across = Point2D::new(into.y.abs(), into.x.abs());
    let col = |c: Point2D| c.x * across.x + c.y * across.y;
    let mut ctx = Pieces { editor, fence: &fence_set, from_wall: &from_wall, into, centre, style, kit, taken: HashSet::default() };
    // Layouts that fill their whole bed set their pieces first, on clear bed.
    if matches!(layout, GardenLayout::Vegetable | GardenLayout::Flowers | GardenLayout::Orchard | GardenLayout::WorkYard) {
        let pieces = style.pieces_for(layout);
        if !pieces.is_empty() {
            let free: Vec<Point2D> = bed.iter().copied().filter(|c| !big_trees.iter().any(|&t| near(t, *c, 1))).collect();
            let taken = place_pieces(&mut ctx, &pieces, &free, rng).await;
            bed.retain(|c| !taken.contains(c));
            occupied.extend(taken);
        }
    }

    match layout {
        GardenLayout::Vegetable => {
            // Two rows to a bed, a path row between beds, the paths running
            // away from the house. Each bed grows one vegetable; a gourd bed
            // is a row of stems with the fruit on the row beside, here and
            // there.
            let mut bands: Vec<i32> = bed.iter().map(|&c| col(c).div_euclid(3)).collect();
            bands.sort();
            bands.dedup();
            let crop_of: HashMap<i32, &str> = bands.iter().map(|&b| (b, rng.choose(&style.crops).as_str())).collect();
            let toward = cardinal_facing(across);
            let in_bed: HashSet<Point2D> = bed.iter().copied().collect();
            for &c in &bed {
                let Some(h) = height_at(c) else { continue; };
                let k = col(c).rem_euclid(3);
                occupied.insert(c);
                if k == 2 {
                    put_forced(editor, c.x, h - 1, c.y, "minecraft:dirt_path").await;
                    continue;
                }
                put_forced(editor, c.x, h - 1, c.y, "minecraft:farmland[moisture=7]").await;
                let crop = crop_of[&col(c).div_euclid(3)];
                let Some(gourd) = crop.strip_prefix("minecraft:").filter(|g| matches!(*g, "pumpkin" | "melon")) else {
                    put(editor, c.x, h, c.y, crop).await;
                    continue;
                };
                // The stem row (k 0) reaches across to the fruit row (k 1).
                let fruit_at = |f: Point2D| in_bed.contains(&f) && hash01(f.x, f.y, salt ^ 0x51) < 0.5;
                if k == 0 {
                    let stem = if fruit_at(c + across) {
                        format!("minecraft:attached_{gourd}_stem[facing={toward}]")
                    } else {
                        format!("minecraft:{gourd}_stem[age=7]")
                    };
                    put(editor, c.x, h, c.y, &stem).await;
                } else if fruit_at(c) {
                    put(editor, c.x, h, c.y, crop).await;
                }
            }
        }
        GardenLayout::Flowers => {
            // A cottage border: beds along the fence on bare soil, lawn in
            // the middle. Tall flowers and the odd bush against the fence,
            // low ones in front, each kind in drifts of a few cells.
            let by_fence = |c: Point2D, r: i32| {
                (-r..=r).any(|dx| (-r..=r).any(|dz| fence_set.contains(&(c + Point2D::new(dx, dz)))))
            };
            // Two deep where the garden leaves lawn behind that, else one.
            let deep = bed.len() > 40;
            let kinds: Vec<&str> = style.flowers.iter().map(|f| f.as_str()).collect();
            let tall: Vec<&str> = style.tall_flowers.iter().map(|f| f.as_str()).collect();
            let drift = |c: Point2D, salt2: u32, n: usize| ((value_noise(c, 3, salt ^ salt2) * n as f32) as usize).min(n - 1);
            for &c in &bed {
                let back = by_fence(c, 1);
                if !back && !(deep && by_fence(c, 2)) {
                    continue;
                }
                occupied.insert(c);
                let Some(h) = height_at(c) else { continue; };
                if !style.flower_soil.is_empty() {
                    let soil = &style.flower_soil[(hash01(c.x, c.y, salt ^ 0x31) * style.flower_soil.len() as f32) as usize];
                    put_forced(editor, c.x, h - 1, c.y, soil).await;
                }
                let r = hash01(c.x, c.y, salt ^ 0x33);
                if back && !tall.is_empty() && r < 0.55 {
                    let kind = tall[drift(c, 0x35, tall.len())];
                    put(editor, c.x, h, c.y, &format!("{kind}[half=lower]")).await;
                    put(editor, c.x, h + 1, c.y, &format!("{kind}[half=upper]")).await;
                } else if back && r < 0.65 {
                    put(editor, c.x, h, c.y, "minecraft:azalea_leaves[persistent=true]").await;
                } else if r < 0.9 && !kinds.is_empty() {
                    put(editor, c.x, h, c.y, kinds[drift(c, 0x37, kinds.len())]).await;
                } else if r < 0.95 {
                    put(editor, c.x, h, c.y, "minecraft:fern").await;
                }
            }
        }
        GardenLayout::Orchard => {
            // Full-size trees where they fit (planted above), else small fruit
            // trees on a 4-cell spacing; grass and a few flowers between.
            let mut trees: Vec<Point2D> = big_trees.clone();
            let mut spots: Vec<Point2D> = bed
                .iter()
                .copied()
                .filter(|&c| CARDINALS_2D.iter().all(|d| set.contains(&(c + *d)) && !fence_set.contains(&(c + *d)) && !clear.contains(&(c + *d))))
                .collect();
            rng.shuffle(&mut spots);
            for c in spots {
                if !big_trees.is_empty() {
                    break;
                }
                if trees.iter().any(|t| (t.x - c.x).abs().max((t.y - c.y).abs()) < 4) {
                    continue;
                }
                let Some(h) = height_at(c) else { continue; };
                let tree = pick_tree(&style.trees.fruit, rng);
                generate_tree(tree, editor, Point3D::new(c.x, h, c.y), rng, &wood_palette(theme.wood)).await;
                trees.push(c);
            }
            // A hive beside one trunk, for the blossom.
            let hive = trees.iter().find_map(|t| {
                CARDINALS_2D.iter().map(|d| *t + *d).find(|n| bed.contains(n) && !trees.contains(n))
            });
            if let Some(c) = hive {
                if let Some(h) = height_at(c) {
                    put(editor, c.x, h, c.y, &format!("minecraft:beehive[facing={}]", cardinal_facing(into))).await;
                }
            }
            for &c in &bed {
                occupied.insert(c);
                if Some(c) == hive || trees.iter().any(|t| (t.x - c.x).abs().max((t.y - c.y).abs()) <= 1) {
                    continue;
                }
                let Some(h) = height_at(c) else { continue; };
                let roll = rng.rand_i32_range(0, 100);
                let plant = match roll {
                    0..=11 => rng.choose(&style.flowers).as_str(),
                    12..=44 => "minecraft:short_grass",
                    45..=51 => "minecraft:fern",
                    _ => continue,
                };
                put(editor, c.x, h, c.y, plant).await;
            }
        }
        GardenLayout::Courtyard => {
            // The culture's pieces (palms, a bench against the back wall,
            // pots), then the floor paved in patches from the palette.
            let taken = place_pieces(&mut ctx, &style.pieces_for(layout), &bed, rng).await;
            let pave = BlockRef::Role { role: crate::generator::materials::MaterialRole::PrimaryStone, form: None, fallback: None }.resolve(kit, rng);
            for &c in &bed {
                if occupied.contains(&c) || taken.contains(&c) {
                    continue;
                }
                let Some(h) = height_at(c) else { continue; };
                if value_noise(c, 3, salt ^ 0x21) > 0.45 {
                    put_forced(editor, c.x, h - 1, c.y, &pave).await;
                }
            }
            for &c in &bed {
                occupied.insert(c);
            }
        }
        GardenLayout::Zen => {
            // Raked gravel; a few set rocks on moss; a stone lantern; a clipped
            // shrub or two by the fence.
            for &c in &bed {
                let Some(h) = height_at(c) else { continue; };
                if big_trees.iter().any(|&t| near(t, c, 1)) {
                    continue;
                }
                put_forced(editor, c.x, h - 1, c.y, theme.rake).await;
            }
            let mut spots: Vec<Point2D> = bed.iter().copied().filter(|&c| square_in(&bed_set, c, 1)).collect();
            rng.shuffle(&mut spots);
            let want = (bed.len() / 20).clamp(1, 8);
            let mut rocks: Vec<Point2D> = Vec::new();
            for c in spots {
                if rocks.len() >= want {
                    break;
                }
                if rocks.iter().chain(big_trees.iter()).any(|&r| near(r, c, 3)) {
                    continue;
                }
                let Some(h) = height_at(c) else { continue; };
                let rock = *rng.choose(theme.rocks);
                put(editor, c.x, h, c.y, rock).await;
                if rng.percent(35) {
                    put(editor, c.x, h + 1, c.y, rock).await;
                }
                for d in CARDINALS_2D {
                    let n = c + d;
                    if let Some(hn) = height_at(n) {
                        put_forced(editor, n.x, hn - 1, n.y, "minecraft:moss_block").await;
                        if rng.percent(30) {
                            put(editor, n.x, hn, n.y, "minecraft:moss_carpet").await;
                        }
                    }
                }
                rocks.push(c);
            }
            let free: Vec<Point2D> = bed
                .iter()
                .copied()
                .filter(|c| !rocks.iter().chain(big_trees.iter()).any(|&r| near(r, *c, 1)))
                .collect();
            place_pieces(&mut ctx, &style.pieces_for(layout), &free, rng).await;
            for &c in &bed {
                occupied.insert(c);
            }
        }
        GardenLayout::Pond => {
            let water = garden_pond(editor, &bed, &from_wall, &big_trees, rng).await;
            // Rocks on the rim, lily pads on the water.
            let rim: Vec<Point2D> = bed
                .iter()
                .copied()
                .filter(|c| !water.contains(c) && CARDINALS_2D.iter().any(|d| water.contains(&(*c + *d))))
                .collect();
            for &c in &rim {
                let Some(h) = height_at(c) else { continue; };
                if hash01(c.x, c.y, salt ^ 0x41) < 0.3 {
                    put(editor, c.x, h, c.y, *rng.choose(theme.rocks)).await;
                    occupied.insert(c);
                } else {
                    put_forced(editor, c.x, h - 1, c.y, "minecraft:moss_block").await;
                }
            }
            for &c in &water {
                if let Some(h) = height_at(c) {
                    if hash01(c.x, c.y, salt ^ 0x43) < 0.2 {
                        put(editor, c.x, h, c.y, "minecraft:lily_pad").await;
                    }
                }
                occupied.insert(c);
            }
            let free: Vec<Point2D> = bed
                .iter()
                .copied()
                .filter(|c| !water.contains(c) && !occupied.contains(c) && !rim.contains(c) && !big_trees.iter().any(|&t| near(t, *c, 1)))
                .collect();
            let taken = place_pieces(&mut ctx, &style.pieces_for(layout), &free, rng).await;
            for c in free.iter().copied().filter(|c| !taken.contains(c)) {
                let Some(h) = height_at(c) else { continue; };
                if hash01(c.x, c.y, salt ^ 0x45) < 0.15 {
                    put(editor, c.x, h, c.y, "minecraft:fern").await;
                }
            }
            for &c in &bed {
                occupied.insert(c);
            }
        }
        GardenLayout::Moss => {
            // Moss under ferns, a bamboo clump by the back fence, clipped shrubs.
            for &c in &bed {
                let Some(h) = height_at(c) else { continue; };
                if value_noise(c, 2, salt ^ 0x31) > 0.3 {
                    put_forced(editor, c.x, h - 1, c.y, "minecraft:moss_block").await;
                }
            }
            let free: Vec<Point2D> = bed.iter().copied().filter(|c| !big_trees.iter().any(|&t| near(t, *c, 2))).collect();
            let taken = place_pieces(&mut ctx, &style.pieces_for(layout), &free, rng).await;
            for c in free.iter().copied().filter(|c| !taken.contains(c)) {
                let Some(h) = height_at(c) else { continue; };
                let r = hash01(c.x, c.y, salt ^ 0x33);
                if r < 0.18 {
                    put(editor, c.x, h, c.y, "minecraft:fern").await;
                } else if r < 0.22 {
                    put(editor, c.x, h, c.y, "minecraft:moss_carpet").await;
                }
            }
            for &c in &bed {
                occupied.insert(c);
            }
        }
        GardenLayout::Overgrown => {
            // Grass and weeds over everything; dead bushes where it is sand.
            for &c in &bed {
                let Some(h) = height_at(c) else { continue; };
                let ground = editor.current_block_id(Point3D::new(c.x, h - 1, c.y));
                let sandy = ground.as_ref().is_some_and(|g| g.as_str().ends_with("sand"));
                let r = hash01(c.x, c.y, salt ^ 0x5D);
                if sandy {
                    if r < 0.12 {
                        put(editor, c.x, h, c.y, "minecraft:dead_bush").await;
                    }
                } else if r < 0.30 {
                    put(editor, c.x, h, c.y, "minecraft:short_grass").await;
                } else if r < 0.45 {
                    put(editor, c.x, h, c.y, "minecraft:tall_grass[half=lower]").await;
                    put(editor, c.x, h + 1, c.y, "minecraft:tall_grass[half=upper]").await;
                } else if r < 0.57 {
                    put(editor, c.x, h, c.y, "minecraft:fern").await;
                } else if r < 0.63 {
                    put(editor, c.x, h, c.y, "minecraft:oak_leaves[persistent=true]").await;
                }
                occupied.insert(c);
            }
        }
        GardenLayout::Scorched => {
            // Burnt ground over the whole garden (the path stays): coarse
            // dirt and gravel in patches, a dead bush here and there.
            for &c in inner.iter().filter(|c| !clear.contains(c)) {
                let Some(h) = height_at(c) else { continue; };
                let ground = editor.current_block_id(Point3D::new(c.x, h - 1, c.y));
                let soil = ground.as_ref().is_some_and(|g| {
                    let n = g.as_str().trim_start_matches("minecraft:");
                    matches!(n, "grass_block" | "dirt" | "podzol" | "rooted_dirt" | "moss_block" | "farmland")
                });
                let r = hash01(c.x, c.y, salt ^ 0x6B);
                if soil {
                    let burnt = if value_noise(c, 2, salt ^ 0x6C) > 0.55 { "minecraft:gravel" } else { "minecraft:coarse_dirt" };
                    if r < 0.8 {
                        put_forced(editor, c.x, h - 1, c.y, burnt).await;
                    }
                }
                if r > 0.94 {
                    put(editor, c.x, h, c.y, "minecraft:dead_bush").await;
                }
                occupied.insert(c);
            }
        }
        GardenLayout::WorkYard => {
            let extras = &style.yard_extras;
            let mut spots = bed.clone();
            rng.shuffle(&mut spots);
            let n = (bed.len() / 8).clamp(1, 7);
            let mut done: Vec<Point2D> = Vec::new();
            for c in spots {
                if done.len() >= n {
                    break;
                }
                if done.iter().any(|p| (p.x - c.x).abs().max((p.y - c.y).abs()) < 2) {
                    continue;
                }
                let Some(h) = height_at(c) else { continue; };
                put(editor, c.x, h, c.y, rng.choose(extras).as_str()).await;
                occupied.insert(c);
                done.push(c);
            }
        }
    }

    // Tufts on the open lawn left over: grass and the odd fern or flower; on
    // sand the odd dead bush.
    for &c in &inner {
        if occupied.contains(&c) || clear.contains(&c) {
            continue;
        }
        let r = hash01(c.x, c.y, salt ^ 0x77);
        let Some(tuft) = style.tufts.iter().find(|t| r < t.below) else { continue };
        let tuft = if tuft.block == "$flower" {
            if style.flowers.is_empty() {
                continue;
            }
            style.flowers[(c.x + c.y).rem_euclid(style.flowers.len() as i32) as usize].as_str()
        } else {
            tuft.block.as_str()
        };
        let Some(h) = height_at(c) else { continue; };
        put(editor, c.x, h, c.y, tuft).await;
    }
    (layout, special, walled, wall_cells)
}

/// One of a culture's tree species; a list of one takes no draw.
fn pick_tree(species: &[Tree], rng: &mut RNG) -> Tree {
    match species {
        [one] => *one,
        _ => *rng.choose(species),
    }
}

/// The garden pond: in the middle of the bed, seeded at the middle of the
/// garden's depth nearest its middle column, up to a fifth of the bed, on
/// cells two or more from the wall with the bed all round and clear of trees.
/// Returns its cells.
async fn garden_pond(
    editor: &Editor,
    bed: &[Point2D],
    from_wall: &HashMap<Point2D, i32>,
    trees: &[Point2D],
    rng: &mut RNG,
) -> HashSet<Point2D> {
    let bed_set: HashSet<Point2D> = bed.iter().copied().collect();
    let ok = |c: Point2D| {
        from_wall.get(&c).is_some_and(|&d| d >= 2)
            && square_in(&bed_set, c, 1)
            && !trees.iter().any(|t| (t.x - c.x).abs().max((t.y - c.y).abs()) <= 2)
    };
    let mut seeds: Vec<Point2D> = bed.iter().copied().filter(|&c| ok(c)).collect();
    let deepest = seeds.iter().map(|c| from_wall[c]).max().unwrap_or(0);
    let n = seeds.len().max(1) as i32;
    let mid = seeds.iter().fold(Point2D::new(0, 0), |a, c| a + *c) / n;
    seeds.sort_by_key(|c| ((from_wall[c] - (deepest + 2) / 2).abs() * 4 + (c.x - mid.x).abs() + (c.y - mid.y).abs(), c.x, c.y));
    let size = PondSize { min_cells: 3, max_cells: (bed.len() / 5).clamp(3, 18) };
    let salt = rng.next_i64() as u32;
    carve_pond(editor, &seeds, &ok, size, Some("minecraft:mud"), salt)
        .await
        .map(|p| p.cells.into_iter().collect())
        .unwrap_or_default()
}

/// Whether a garden is walled and closed rather than fenced, by its culture's
/// rule and its house's frontage x depth.
pub fn roll_walled(style: &GardenStyle, house_area: i32, rng: &mut RNG) -> bool {
    let rule = &style.walled;
    rule.always || rng.percent(if house_area >= rule.big_house_area { rule.big } else { rule.other })
}

/// A walled garden's wall on the fence cells, closed all round (the house is
/// the way in): two blocks high, a base course and an upper course (each
/// weathered in patches by noise) under a slab coping, with pilasters a block
/// taller at the corners, the ends and every fourth cell of a straight run;
/// and, in the cultures that have one, a climbing plant spilling over the
/// coping here and there, with vines down the inside face.
async fn courtyard_wall(
    editor: &Editor,
    fence: &[Point2D],
    fence_set: &HashSet<Point2D>,
    inner: &HashSet<Point2D>,
    style: &GardenStyle,
    kit: &Kit<'_>,
    salt: u32,
    rng: &mut RNG,
) {
    let world = editor.world();
    let wall = &style.wall;
    // The wall's blocks, from the house's palette where the style names roles.
    let pier = wall.pier.resolve(kit, rng);
    let pier_cap = wall.pier_cap.resolve(kit, rng);
    let base = wall.base.resolve(kit, rng);
    let body = wall.body.resolve(kit, rng);
    let coping = wall.coping.resolve(kit, rng);
    let style = wall;
    let f = |c: Point2D, dx: i32, dz: i32| fence_set.contains(&(c + Point2D::new(dx, dz)));
    for &c in fence {
        let Some(h) = world.get_ocean_floor_height_at(c) else { continue; };
        let (ew, ns) = (f(c, 1, 0) || f(c, -1, 0), f(c, 0, 1) || f(c, 0, -1));
        let links = CARDINALS_2D.iter().filter(|d| fence_set.contains(&(c + **d))).count();
        let corner = ew && ns;
        let run = if ew { c.x } else { c.y };
        if corner || links <= 1 || run.rem_euclid(4) == 0 {
            for y in h..=h + 2 {
                put(editor, c.x, y, c.y, &pier).await;
            }
            if corner {
                put(editor, c.x, h + 3, c.y, &pier_cap).await;
            }
            continue;
        }
        put(editor, c.x, h, c.y, &base).await;
        put(editor, c.x, h + 1, c.y, &body).await;
        // The creeper: broad noise picks the patches, per-cell noise rags
        // their edges and leaves gaps.
        let grow = 0.65 * value_noise(c, 4, salt ^ 0x65) + 0.35 * hash01(c.x, c.y, salt ^ 0x67);
        let Some((a, b)) = style.creeper.as_ref().filter(|_| grow > 0.6) else {
            put(editor, c.x, h + 2, c.y, &coping).await;
            continue;
        };
        let leaves = |k: u32| if hash01(c.x, c.y, salt ^ k) < 0.55 { a.as_str() } else { b.as_str() };
        put(editor, c.x, h + 2, c.y, leaves(0x69)).await;
        // Thick in the middle of a patch: a second tuft on top.
        if grow > 0.72 && hash01(c.x, c.y, salt ^ 0x6b) < 0.5 {
            put(editor, c.x, h + 3, c.y, leaves(0x6d)).await;
        }
        for d in CARDINALS_2D {
            let n = c + d;
            let r = hash01(n.x, n.y, salt ^ 0x6f);
            if !inner.contains(&n) || r > 0.6 {
                continue;
            }
            // Vines down the inside face, hanging from the wall at `-d`, one
            // block or two.
            let vine = format!("minecraft:vine[{}=true]", cardinal_facing(-d));
            put(editor, n.x, h + 1, n.y, &vine).await;
            if r < 0.25 {
                put(editor, n.x, h, n.y, &vine).await;
            }
        }
    }
}


/// What a layout's pieces need to know about the garden.
struct Pieces<'a> {
    editor: &'a Editor,
    fence: &'a HashSet<Point2D>,
    from_wall: &'a HashMap<Point2D, i32>,
    into: Point2D,
    centre: Point2D,
    style: &'a GardenStyle,
    kit: &'a Kit<'a>,
    /// Cells taken by a piece so far, with a ring round each kept clear.
    taken: HashSet<Point2D>,
}

/// Set a layout's pieces on cells of `free`, in order: features by name
/// (where each goes is `set_pieces::placement`) and the groups
/// `azalea_shrubs`, `palms` and `pots`. Counts grow with the bed. Returns the
/// cells taken, with a ring round each piece.
async fn place_pieces(p: &mut Pieces<'_>, names: &[String], free: &[Point2D], rng: &mut RNG) -> HashSet<Point2D> {
    let world = p.editor.world();
    let height_at = |c: Point2D| world.get_ocean_floor_height_at(c);
    let toward = -p.into;
    let across = Point2D::new(p.into.y.abs(), p.into.x.abs());
    let col = |c: Point2D| c.x * across.x + c.y * across.y;
    let near = |a: Point2D, b: Point2D, r: i32| (a.x - b.x).abs().max((a.y - b.y).abs()) <= r;
    let n = free.len();
    for name in names {
        let open: Vec<Point2D> = free.iter().copied().filter(|c| !p.taken.contains(c)).collect();
        let open_set: HashSet<Point2D> = open.iter().copied().collect();
        match name.as_str() {
            "azalea_shrubs" => {
                // Clipped azalea against the fence, some two cells long.
                let want = (n / 25).clamp(1, 5);
                let mut by_fence: Vec<Point2D> =
                    open.iter().copied().filter(|&c| CARDINALS_2D.iter().any(|d| p.fence.contains(&(c + *d)))).collect();
                rng.shuffle(&mut by_fence);
                let mut done: Vec<Point2D> = Vec::new();
                for c in by_fence {
                    if done.len() >= want {
                        break;
                    }
                    if done.iter().any(|q| (q.x - c.x).abs() + (q.y - c.y).abs() < 4) {
                        continue;
                    }
                    let Some(h) = height_at(c) else { continue; };
                    let leaves = if rng.percent(50) {
                        "minecraft:flowering_azalea_leaves[persistent=true]"
                    } else {
                        "minecraft:azalea_leaves[persistent=true]"
                    };
                    put(p.editor, c.x, h, c.y, leaves).await;
                    p.taken.insert(c);
                    if rng.percent(50) {
                        let along = CARDINALS_2D.iter().map(|d| c + *d).find(|q| {
                            open_set.contains(q) && !p.taken.contains(q) && CARDINALS_2D.iter().any(|d| p.fence.contains(&(*q + *d)))
                        });
                        if let Some(q) = along {
                            if let Some(hq) = height_at(q) {
                                put(p.editor, q.x, hq, q.y, leaves).await;
                                p.taken.insert(q);
                            }
                        }
                    }
                    done.push(c);
                }
            }
            "palms" => {
                // Date palms toward the back, well apart.
                let want = (n / 40).clamp(1, 3);
                let mut spots: Vec<Point2D> = open
                    .iter()
                    .copied()
                    .filter(|&c| p.from_wall.get(&c).is_some_and(|&d| d >= 3) && square_in(&open_set, c, 1))
                    .collect();
                rng.shuffle(&mut spots);
                spots.sort_by_key(|c| std::cmp::Reverse(p.from_wall.get(c).copied().unwrap_or(0)));
                let mut palms: Vec<Point2D> = Vec::new();
                for c in spots {
                    if palms.len() >= want {
                        break;
                    }
                    if palms.iter().any(|&q| near(q, c, 4)) {
                        continue;
                    }
                    let Some(h) = height_at(c) else { continue; };
                    generate_tree(Tree::Palm, p.editor, Point3D::new(c.x, h, c.y), rng, &wood_palette("jungle")).await;
                    palms.push(c);
                    for dx in -1..=1 {
                        for dz in -1..=1 {
                            p.taken.insert(c + Point2D::new(dx, dz));
                        }
                    }
                }
            }
            "pots" => {
                // Pots and potted plants about the bed.
                if p.style.pots.is_empty() {
                    continue;
                }
                let want = (n / 10).clamp(1, 8);
                let mut spots = open.clone();
                rng.shuffle(&mut spots);
                let mut done: Vec<Point2D> = Vec::new();
                for c in spots {
                    if done.len() >= want {
                        break;
                    }
                    if done.iter().any(|q| near(*q, c, 1)) || p.taken.contains(&c) {
                        continue;
                    }
                    let Some(h) = height_at(c) else { continue; };
                    let pot = rng.choose(&p.style.pots).as_str();
                    if pot == "minecraft:flowering_azalea" || pot == "minecraft:azalea" {
                        put_forced(p.editor, c.x, h - 1, c.y, "minecraft:grass_block").await;
                    }
                    put(p.editor, c.x, h, c.y, pot).await;
                    p.taken.insert(c);
                    done.push(c);
                }
            }
            feature => {
                let Some(r) = set_pieces::radius(feature) else { continue };
                let foot: Vec<Point2D> = set_pieces::footprint(feature).into_iter().map(|o| set_pieces::turn(o, toward)).collect();
                let fits = |c: Point2D| foot.iter().all(|o| open_set.contains(&(c + *o)));
                let mut spots: Vec<Point2D> = match set_pieces::placement(feature) {
                    set_pieces::Placement::Open => open.iter().copied().filter(|&c| fits(c) && square_in(&open_set, c, r.max(1))).collect(),
                    _ => open.iter().copied().filter(|&c| fits(c) && p.fence.contains(&(c + p.into))).collect(),
                };
                let want = match set_pieces::placement(feature) {
                    set_pieces::Placement::Open if feature == "stone_lantern" => (n / 60).clamp(1, 3),
                    set_pieces::Placement::Open => 1,
                    _ => 1,
                };
                match set_pieces::placement(feature) {
                    set_pieces::Placement::BackMiddle => spots.sort_by_key(|c| ((col(*c) - col(p.centre)).abs(), c.x, c.y)),
                    set_pieces::Placement::BackEnd => spots.sort_by_key(|c| (std::cmp::Reverse((col(*c) - col(p.centre)).abs()), c.x, c.y)),
                    set_pieces::Placement::Open => rng.shuffle(&mut spots),
                }
                let mut done: Vec<Point2D> = Vec::new();
                for c in spots {
                    if done.len() >= want {
                        break;
                    }
                    if done.iter().any(|&q| near(q, c, 5)) || foot.iter().any(|o| p.taken.contains(&(c + *o))) {
                        continue;
                    }
                    let Some(h) = height_at(c) else { continue; };
                    set_pieces::build(p.editor, feature, c, h, toward, p.kit, rng).await;
                    for o in &foot {
                        for dx in -1..=1 {
                            for dz in -1..=1 {
                                p.taken.insert(c + *o + Point2D::new(dx, dz));
                            }
                        }
                    }
                    done.push(c);
                }
            }
        }
    }
    p.taken.clone()
}









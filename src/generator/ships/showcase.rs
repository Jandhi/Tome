//! Ship showcase: builds a grid of ships on open water and renders each one close up
//! (isometric, top-down, the four elevations, the hull out of the water, and a cutaway per
//! interior level), so the ship generator can be judged visually without a server or a whole
//! town. Wood, hull shape and
//! sails are rolled the way the fleet pass rolls them ([`fleet::roll_ship`]).
//! Entry point: `cargo run --profile fast -- --ships [options]`.

use std::path::{Path, PathBuf};

use crate::editor::World;
use crate::generator::buildings_v2::Culture;
use crate::generator::data::LoadedData;
use crate::geometry::{Cardinal, Point2D, Point3D, Rect3D};
use crate::noise::{Seed, RNG};
use crate::outputs::{Artifact, Outputs};
use crate::render::elevation::{render_elevation_with, ElevationSide};
use crate::render::grid::VoxelGrid;
use crate::render::iso::{render_iso_with, IsoCamera};
use crate::render::light::Lighting;
use crate::render::perspective::{contact_sheet, render_cutaway};
use crate::render::topdown::render_topdown_with;
use crate::render::{render_views, RenderOptions, Scene};

use super::additions::bowsprit::bowsprit_reach;
use super::hull::max_beam;
use super::keel::keel_depth;
use super::tuning::{DEFAULT_BEAM_RATIO, KEEL_CLEARANCE, SHIP_LENGTHS};
use super::{build_ship, fleet, ShipCtx, Fittings, RiggingMaterial, ShipOutput, SizeTier, Structures};

/// Shortest and longest `--size <length>`: the smallest ship towns build, and the longest
/// one the ship tests build.
pub const LENGTH_RANGE: std::ops::RangeInclusive<i32> = 14..=100;

/// Sea level of the test world (first cell above the water).
const WATER_Y: i32 = 64;
/// Water kept around each ship in its crops.
const CROP_PAD: i32 = 3;
/// Blocks shown above the weather deck in its own views, more where a structure stands taller.
const DECK_VIEW_HEIGHT: i32 = 7;
/// Every ship sails east, so its length runs across the image: the south elevation is the
/// starboard side and the east one looks at the bow.
const HEADING: Cardinal = Cardinal::East;
/// Widest the overview's isometric views may get, in pixels.
const OVERVIEW_MAX_W: i32 = 4000;

/// Which ships to build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShipSize {
    /// Every length towns use, smallest first.
    Mixed,
    /// The lengths towns use in one size tier.
    Tier(SizeTier),
    /// One tip-to-tip keel length.
    Length(i32),
}

impl ShipSize {
    pub fn parse(s: &str) -> anyhow::Result<ShipSize> {
        Ok(match s {
            "mixed" => ShipSize::Mixed,
            "small" => ShipSize::Tier(SizeTier::Small),
            "medium" => ShipSize::Tier(SizeTier::Medium),
            "large" => ShipSize::Tier(SizeTier::Large),
            "huge" => ShipSize::Tier(SizeTier::Huge),
            _ => match s.parse::<i32>() {
                Ok(n) if LENGTH_RANGE.contains(&n) => ShipSize::Length(n),
                _ => anyhow::bail!(
                    "unknown --size {s} (small|medium|large|huge|mixed, or a length from {} to {})",
                    LENGTH_RANGE.start(), LENGTH_RANGE.end(),
                ),
            },
        })
    }

    /// The keel lengths this size covers, smallest first. Ships cycle through them.
    pub fn lengths(self) -> Vec<i32> {
        let mut lengths: Vec<i32> = match self {
            ShipSize::Mixed => SHIP_LENGTHS.to_vec(),
            ShipSize::Tier(t) => SHIP_LENGTHS.iter().copied().filter(|&l| SizeTier::from_length(l) == t).collect(),
            ShipSize::Length(l) => vec![l],
        };
        lengths.sort_unstable();
        lengths
    }

    /// Name in the output directory.
    pub fn tag(self) -> String {
        match self {
            ShipSize::Mixed => "mixed".into(),
            ShipSize::Tier(t) => format!("{t:?}").to_lowercase(),
            ShipSize::Length(l) => format!("length{l}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ShowcaseOptions {
    pub culture: Culture,
    pub size: ShipSize,
    pub seed: i64,
    pub count: usize,
    /// Which deck structures to force on or off.
    pub structures: Structures,
    /// Which small fittings to force on or off.
    pub fittings: Fittings,
    /// What to rig the ships with, instead of rolling it.
    pub rigging: Option<RiggingMaterial>,
    /// Pixels per block for the top-down and elevation views; iso tiles are twice this.
    pub px: u32,
    /// Light the exterior views (the dry hull and the cutaways stay unlit). `None` renders them unlit.
    pub lighting: Option<Lighting>,
    /// Which artifacts to write. Renders are always written.
    pub out: Outputs,
}

/// One ship as built.
pub struct ShowcaseShip {
    pub length: i32,
    pub palette: String,
    pub sails: super::SailState,
    pub ship: ShipOutput,
    /// Its own blocks' bounds, padded with [`CROP_PAD`] of water around it.
    pub region: Rect3D,
}

/// The built grid: `dry` holds the ships over the bare seabed, `scene` has the sea filled in.
pub struct Fleet {
    pub ships: Vec<ShowcaseShip>,
    pub dry: Scene,
    pub scene: Scene,
}

/// Grid cell (x, z) that holds a ship of `length` with open water around it: along x the
/// hull, the bowsprit ahead and the rudder and spanker boom astern; along z the hull or the
/// yards, whichever is wider.
fn cell_size(length: i32) -> Point2D {
    let margin = 2 * CROP_PAD + 2;
    // `bowsprit_reach` is 0 for Small ships, but they do get a bowsprit.
    let overhang = bowsprit_reach(length).max(length / 3 + 2);
    Point2D::new(
        length + 2 * overhang + margin,
        max_beam(length, DEFAULT_BEAM_RATIO).max(length / 2) + 2 * margin,
    )
}

/// Build the ships with the structures they roll. See [`build_fleet_with`].
#[cfg(test)]
pub async fn build_fleet(culture: Culture, size: ShipSize, seed: i64, count: usize) -> anyhow::Result<Fleet> {
    build_fleet_with(culture, size, seed, count, Structures::default(), Fittings::default(), None).await
}

/// Build the ships offline. Ship `i` draws from its own stream of the seed, so it gets the
/// same wood, hull shape and sails whatever the size or count.
pub async fn build_fleet_with(
    culture: Culture,
    size: ShipSize,
    seed: i64,
    count: usize,
    structures: Structures,
    fittings: Fittings,
    rigging: Option<RiggingMaterial>,
) -> anyhow::Result<Fleet> {
    let data = LoadedData::load()?;
    let palettes = fleet::ship_palettes(&data, culture);
    anyhow::ensure!(!palettes.is_empty(), "no ship palettes for {culture:?} (data/ships.yaml)");

    let lengths = size.lengths();
    let longest = *lengths.last().expect("every size covers at least one length");
    let cell = cell_size(longest);
    let cols = (count as f64).sqrt().ceil().max(1.0) as i32;
    let rows = (count as i32 + cols - 1) / cols;
    let floor_y = WATER_Y - keel_depth(longest) - KEEL_CLEARANCE;
    let build_area = Rect3D::from_points(
        Point3D::new(0, 0, 0),
        Point3D::new(cols * cell.x - 1, WATER_Y + longest + 40, rows * cell.y - 1),
    );
    let mut editor = World::synthetic_water(build_area, floor_y, WATER_Y).get_offline_editor();

    let mut built: Vec<(i32, String, super::SailState, ShipOutput, Point2D)> = Vec::new();
    for i in 0..count {
        let length = lengths[i % lengths.len()];
        let corner = Point2D::new(i as i32 % cols * cell.x, i as i32 / cols * cell.y);
        // The anchor is the stern: back off half a length to centre the hull in its cell.
        let anchor = Point2D::new(corner.x + (cell.x - length) / 2, corner.y + cell.y / 2);
        let mut rng = RNG::from_seed_and_string(Seed(seed), &format!("ship{i}"));
        let (palette, spec) = fleet::roll_ship(&mut rng, &palettes, HEADING, length);
        let mut spec = spec.with_structures(structures).with_fittings(fittings);
        spec.rigging = rigging;
        let mut ship_rng = rng.derive();
        let mut ctx = ShipCtx::new(&mut editor, &data, palette, &mut ship_rng);
        let ship = build_ship(&mut ctx, &spec, anchor).await;
        built.push((length, palette.id.clone().into(), spec.sail_state, ship, corner));
    }
    editor.flush_buffer().await;

    let dry = editor.capture_scene();
    let mut ships = Vec::new();
    for (length, palette, sails, ship, corner) in built {
        // Everything solid above the seabed in the ship's cell is the ship.
        let bounds = solid_bounds(&dry, |p| {
            p.y >= floor_y
                && (corner.x..corner.x + cell.x).contains(&p.x)
                && (corner.y..corner.y + cell.y).contains(&p.z)
        })
        .ok_or_else(|| anyhow::anyhow!("a ship of length {length} placed no blocks"))?;
        let pad = Point3D::new(CROP_PAD, 0, CROP_PAD);
        ships.push(ShowcaseShip { length, palette, sails, ship, region: Rect3D::from_points(bounds.min() - pad, bounds.max() + pad) });
    }

    // The synthetic world only captures its seabed: fill the sea in around the ships. Cells
    // a ship cleared hold air in the scene, so its hold stays dry.
    let mut scene = dry.clone();
    for x in 0..build_area.size.x {
        for z in 0..build_area.size.z {
            for y in floor_y..WATER_Y {
                let p = Point3D::new(x, y, z);
                if scene.block_str(p).is_none() {
                    scene.insert(p, "minecraft:water");
                }
            }
        }
    }
    Ok(Fleet { ships, dry, scene })
}

/// Build the ships, render each one and the whole grid, and return the output directory.
pub async fn run_showcase(opts: &ShowcaseOptions) -> anyhow::Result<PathBuf> {
    let culture = format!("{:?}", opts.culture).to_lowercase();
    let mut dir_name = format!("{culture}-{}-{}", opts.size.tag(), opts.seed);
    if let Some(l) = &opts.lighting {
        dir_name.push_str(&format!("-{}", l.tag()));
    }
    let out_dir = PathBuf::from("output/ships").join(&dir_name);
    std::fs::create_dir_all(&out_dir)?;

    let mut fleet = build_fleet_with(opts.culture, opts.size, opts.seed, opts.count, opts.structures, opts.fittings, opts.rigging).await?;
    let scene = &mut fleet.scene;
    scene.meta.insert("seed".into(), opts.seed.to_string());
    scene.meta.insert("source".into(), "ships".into());
    scene.meta.insert("showcase".into(), dir_name);
    if opts.out.has(Artifact::Scene) {
        scene.save(out_dir.join("ships.scene"))?;
    }
    if opts.out.has(Artifact::Viewer) {
        crate::render::viewer::write_viewer_html_with(scene, None, &out_dir.join("viewer.html"), opts.lighting)?;
    }

    // Overview: every ship at one scale.
    let size = scene.bounds.size;
    let tile = (2 * opts.px as i32).min(2 * OVERVIEW_MAX_W / (size.x + size.z)).max(4) as u32;
    let overview = RenderOptions { px: opts.px.min(4), iso_tile: tile, region: None, lighting: opts.lighting };
    render_views(scene, &overview, &out_dir, "")?;

    let mut records = Vec::new();
    for (i, s) in fleet.ships.iter().enumerate() {
        let prefix = format!("ship_{i:02}");
        let close = RenderOptions { px: opts.px, iso_tile: 2 * opts.px, region: Some(s.region), lighting: opts.lighting };
        let mut renders: Vec<String> = render_views(&fleet.scene, &close, &out_dir, &format!("{prefix}_"))?
            .iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        renders.extend(render_dry(&fleet.dry, s, &prefix, &out_dir, opts.px)?);
        renders.extend(render_deck(&fleet.scene, s, &prefix, &out_dir, opts.px)?);
        renders.extend(render_levels(&fleet.dry, s, &prefix, &out_dir, opts.px)?);

        let masts = s.ship.masts.as_ref().map_or(0, |m| m.masts.len());
        let levels: Vec<&str> = s.ship.levels.levels.iter().map(|l| l.name).collect();
        let structures: Vec<String> = s
            .ship
            .structures
            .iter()
            .map(|t| format!("{} {}x{}x{}", t.kind.structure_name(), t.size.x, t.size.z, t.size.y))
            .collect();
        let fittings: Vec<&str> = s.ship.fittings.iter().map(|f| f.name).collect();
        println!(
            "{prefix}: length {} ({:?}), {}, {:?} hull, sails {:?}, {} rigging, beam {}, {masts} mast(s), on deck: {}, fittings: {}, below deck: {}",
            s.length, s.ship.tier, s.palette, s.ship.hull.shape, s.sails, s.ship.rigging.name(), s.ship.hull.max_beam,
            if structures.is_empty() { "nothing".into() } else { structures.join(", ") },
            if fittings.is_empty() { "none".into() } else { fittings.join(", ") },
            if levels.is_empty() { "nothing".into() } else { levels.join(", ") },
        );
        records.push(serde_json::json!({
            "name": prefix,
            "length": s.length,
            "tier": format!("{:?}", s.ship.tier),
            "palette": s.palette,
            "hull_shape": format!("{:?}", s.ship.hull.shape),
            "sails": format!("{:?}", s.sails),
            "beam": s.ship.hull.max_beam,
            "keel_depth": s.ship.keel.depth,
            "masts": masts,
            "structures": structures,
            "fittings": fittings,
            "rigging": s.ship.rigging.name(),
            "levels": levels,
            "region": s.region,
            "renders": renders,
        }));
    }
    if opts.out.has(Artifact::Metrics) {
        let summary = serde_json::json!({ "culture": culture, "seed": opts.seed, "size": opts.size.tag(), "ships": records });
        std::fs::write(out_dir.join("ships.json"), serde_json::to_string_pretty(&summary)?)?;
    }
    println!("{} ships built; output in {}", fleet.ships.len(), out_dir.display());
    Ok(out_dir)
}

/// Bounds of the solid blocks of `scene` that `keep` accepts, `None` when there are none.
fn solid_bounds(scene: &Scene, keep: impl Fn(Point3D) -> bool) -> Option<Rect3D> {
    let mut solid = scene.blocks.keys().copied().filter(|&p| keep(p) && scene.is_solid(p));
    let first = solid.next()?;
    let (lo, hi) = solid.fold((first, first), |(lo, hi), p| {
        (
            Point3D::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z)),
            Point3D::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z)),
        )
    });
    Some(Rect3D::from_points(lo, hi))
}

/// The ship out of the water, so the hull below the waterline shows: one isometric view and
/// the starboard side. Returns the file names.
fn render_dry(dry: &Scene, s: &ShowcaseShip, prefix: &str, out_dir: &Path, px: u32) -> anyhow::Result<Vec<String>> {
    let Some(g) = VoxelGrid::from_scene(dry, Some(s.region)) else { return Ok(Vec::new()) };
    let mut names = Vec::new();
    for (view, pm) in [
        ("iso_se", render_iso_with(&g, IsoCamera::SouthEast, 2 * px, None)?),
        ("elev_south", render_elevation_with(&g, ElevationSide::South, px, None)?),
    ] {
        let name = format!("{prefix}_dry_{view}.png");
        pm.save_png(out_dir.join(&name))?;
        names.push(name);
    }
    Ok(names)
}

/// The weather deck from both ends, cut off below the sails that hide it from the other
/// views. Returns the file names.
fn render_deck(scene: &Scene, s: &ShowcaseShip, prefix: &str, out_dir: &Path, px: u32) -> anyhow::Result<Vec<String>> {
    let (lo, mut hi) = (s.region.min(), s.region.max());
    let tops = s.ship.structures.iter().flat_map(|t| t.tops.values()).map(|y| y + 1);
    hi.y = s.ship.placement.origin.y + tops.fold(s.ship.weather_deck_y + DECK_VIEW_HEIGHT, i32::max);
    let Some(g) = VoxelGrid::from_scene(scene, Some(Rect3D::from_points(lo, hi))) else { return Ok(Vec::new()) };
    let mut names = Vec::new();
    for (view, camera) in [("bow", IsoCamera::SouthEast), ("stern", IsoCamera::NorthWest)] {
        let name = format!("{prefix}_deck_{view}.png");
        render_iso_with(&g, camera, 2 * px, None)?.save_png(out_dir.join(&name))?;
        names.push(name);
    }
    Ok(names)
}

/// Cutaways of a ship's interior: per level a tilted view and an exact top-down, clipped just
/// under the deck above, plus `<prefix>_cutaways.png` with all of them (a row per level, top
/// deck first). Returns the file names.
fn render_levels(dry: &Scene, s: &ShowcaseShip, prefix: &str, out_dir: &Path, px: u32) -> anyhow::Result<Vec<String>> {
    let keel_y = s.ship.placement.origin.y;
    let mut levels: Vec<_> = s.ship.levels.levels.iter().collect();
    levels.sort_by_key(|l| std::cmp::Reverse(l.floor_y));
    let (mut names, mut tiles, mut seen) = (Vec::new(), Vec::new(), Vec::new());
    for level in levels {
        let band = keel_y + level.floor_y..keel_y + level.ceiling_y;
        let Some(cut) = solid_bounds(dry, |p| band.contains(&p.y) && s.region.contains(p)) else { continue };
        let Some(g) = VoxelGrid::from_scene(dry, Some(cut)) else { continue };
        // Very long ships have several lower holds: number the deeper ones.
        let same = seen.iter().filter(|&&n| n == level.name).count();
        seen.push(level.name);
        let label = if same == 0 { level.name.to_string() } else { format!("{}_{}", level.name, same + 1) };
        // As tall as the level is wide, plus its walls seen at a tilt.
        let aspect = ((g.nz + g.ny + 2) as f32 / (g.nx + 2) as f32).min(1.0);
        for (suffix, pm) in [("", render_cutaway(&g, px, aspect)?), ("_top", render_topdown_with(&g, px, None)?)] {
            let name = format!("{prefix}_cutaway_{label}{suffix}.png");
            pm.save_png(out_dir.join(&name))?;
            names.push(name);
            tiles.push(pm);
        }
    }
    if !tiles.is_empty() {
        let name = format!("{prefix}_cutaways.png");
        contact_sheet(&tiles, 2, 8)?.save_png(out_dir.join(&name))?;
        names.push(name);
    }
    Ok(names)
}

#[cfg(test)]
mod tests;

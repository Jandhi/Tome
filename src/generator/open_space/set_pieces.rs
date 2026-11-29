//! Set pieces: small structures any open space places whole (a well, a
//! fountain, a scarecrow, a shrine, a monument), each by name with [`build`].
//! Gardens pick theirs by name in `data/gardens/<culture>.yaml` (`specials`);
//! plazas and parks build their centrepieces here too. [`PIECES`] lists the
//! names.
//!
//! A piece takes its blocks from a [`Kit`]: a palette by material role
//! (`primary_stone` as a wall, `primary_wood` as a fence, ...) where the caller
//! has one, so a garden's well is stone brick in a medieval district and
//! sandstone in a desert one, else the open-space [`Theme`]'s blocks.
//!
//! A piece is written facing north (toward the house, for a garden): `x` runs
//! east, `z` south, `y` up from the ground (`-1` is the ground's top block,
//! `0` the first block above it). [`Piece`] turns it so its north faces the
//! way asked, offsets and sided block states (`facing`, `axis`, a vine's
//! `north=true`) alike. The plaza and park pieces are symmetric and built in
//! world coordinates.

use crate::editor::Editor;
use crate::generator::materials::{Material, MaterialId, MaterialRole, Palette};
use crate::geometry::{Point2D, Point3D};
use crate::minecraft::{string_to_block, BlockForm};
use crate::noise::RNG;
use crate::util::HashMap;

use super::props::{put, put_forced};
use super::theme::Theme;

/// Every piece by name, with the clear square it needs round its centre (`1`
/// is 3x3, `2` is 5x5).
pub const PIECES: [(&str, i32); 16] = [
    ("well", 1),
    ("scarecrow", 1),
    ("arbour", 2),
    ("fountain", 2),
    ("pergola", 1),
    ("tsukubai", 1),
    ("shrine", 1),
    ("bamboo", 1),
    ("stone_lantern", 0),
    ("bench", 0),
    // Plaza and park centrepieces, as those places have always built them.
    ("roofed_well", 1),
    ("spout_fountain", 2),
    ("lantern_basin", 2),
    ("spire", 1),
    ("small_spire", 0),
    ("lantern_monument", 0),
];

/// Where a layout sets a feature it lists as a piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// On clear bed in the open.
    Open,
    /// Against the far fence or wall, as near its middle as fits.
    BackMiddle,
    /// Against the far fence or wall, as far into a corner as fits.
    BackEnd,
}

/// Where a layout sets `name`.
pub fn placement(name: &str) -> Placement {
    match name {
        "bench" => Placement::BackMiddle,
        "bamboo" => Placement::BackEnd,
        _ => Placement::Open,
    }
}

/// The cells `name` stands on, as offsets from its centre facing north.
pub fn footprint(name: &str) -> Vec<Point2D> {
    match name {
        "bench" => vec![Point2D::new(0, 0), Point2D::new(1, 0)],
        _ => {
            let r = radius(name).unwrap_or(0);
            (-r..=r).flat_map(|x| (-r..=r).map(move |z| Point2D::new(x, z))).collect()
        }
    }
}

/// `offset` (written facing north) turned so north faces `toward_house`.
pub fn turn(offset: Point2D, toward_house: Point2D) -> Point2D {
    rotate(offset, turns_from_north(toward_house))
}

/// The clear radius `name` needs, or `None` if there is no such piece.
pub fn radius(name: &str) -> Option<i32> {
    PIECES.iter().find(|(n, _)| *n == name).map(|(_, r)| *r)
}

/// What a piece builds with: a palette (and the materials it names) where
/// the caller has one, the town's open-space theme, and the crops a
/// scarecrow's patch grows.
#[derive(Clone, Copy)]
pub struct Kit<'a> {
    palette: Option<(&'a Palette, &'a HashMap<MaterialId, Material>)>,
    pub theme: &'a Theme,
    crops: &'a [String],
}

impl<'a> Kit<'a> {
    /// Build from a house's palette, falling back to `theme`.
    pub fn with_palette(palette: &'a Palette, materials: &'a HashMap<MaterialId, Material>, theme: &'a Theme) -> Self {
        Kit { palette: Some((palette, materials)), theme, crops: &[] }
    }

    /// Build from the open-space theme alone (plazas, parks, nooks).
    pub fn from_theme(theme: &'a Theme) -> Self {
        Kit { palette: None, theme, crops: &[] }
    }

    /// The crops a scarecrow's patch grows (block strings); none: wheat.
    pub fn with_crops(self, crops: &'a [String]) -> Self {
        Kit { crops, ..self }
    }

    /// The palette's block for `role` in `form`, if the kit has a palette and
    /// it has one.
    pub fn palette_block(&self, role: MaterialRole, form: &BlockForm, rng: &mut RNG) -> Option<String> {
        let (palette, materials) = self.palette?;
        palette.get_block(role, form, materials, rng).map(|id| id.as_str().to_string())
    }

    /// The palette's block for the first of `choices` it has, else `fallback`.
    fn block(&self, choices: &[(MaterialRole, BlockForm)], fallback: &str, rng: &mut RNG) -> String {
        if let Some((palette, materials)) = self.palette {
            for (role, form) in choices {
                if let Some(id) = palette.get_block(*role, form, materials, rng) {
                    return id.as_str().to_string();
                }
            }
        }
        fallback.to_string()
    }

    fn wood(&self, form: BlockForm, fallback: &str, rng: &mut RNG) -> String {
        self.block(&[(MaterialRole::PrimaryWood, form)], fallback, rng)
    }

    fn stone(&self, form: BlockForm, rng: &mut RNG) -> String {
        let fallback = match form {
            BlockForm::Wall => self.theme.wall,
            BlockForm::Slab => self.theme.slab,
            _ => self.theme.stone,
        };
        self.block(&[(MaterialRole::PrimaryStone, form), (MaterialRole::SecondaryStone, form)], fallback, rng)
    }
}

/// Build piece `name` centred on `c` (ground height `h`, the first air above
/// it), turned so its north faces `facing`. Returns false for an unknown name.
pub async fn build(editor: &Editor, name: &str, c: Point2D, h: i32, facing: Point2D, kit: &Kit<'_>, rng: &mut RNG) -> bool {
    let p = Piece { editor, c, h, turns: turns_from_north(facing) };
    use BlockForm as F;
    match name {
        "well" => {
            // A ring of stone wall round a water hole, two wooden posts and a
            // little gable roof with a chain hanging under it.
            let ring = kit.block(&[(MaterialRole::SecondaryStone, F::Wall), (MaterialRole::PrimaryStone, F::Wall)], kit.theme.wall, rng);
            let rubble = kit.block(&[(MaterialRole::SecondaryStone, F::Block)], kit.theme.stone, rng);
            let post = kit.wood(F::Fence, "minecraft:oak_fence", rng);
            let planks = kit.wood(F::Block, "minecraft:oak_planks", rng);
            let stairs = kit.wood(F::Stairs, "minecraft:oak_stairs", rng);
            p.force(0, 0, -3, &rubble).await;
            p.force(0, 0, -2, "minecraft:water").await;
            p.force(0, 0, -1, "minecraft:water").await;
            for (x, z) in RING {
                p.force(x, z, -1, &rubble).await;
                p.put(x, z, 0, &ring).await;
            }
            for x in [-1, 1] {
                p.force(x, 0, 0, &rubble).await;
                p.put(x, 0, 1, &post).await;
                p.put(x, 0, 2, &post).await;
            }
            for x in -1..=1 {
                p.put(x, 0, 3, &planks).await;
                p.put(x, 1, 3, &format!("{stairs}[facing=north]")).await;
                p.put(x, -1, 3, &format!("{stairs}[facing=south]")).await;
            }
            p.put(0, 0, 2, "minecraft:chain").await;
        }
        "scarecrow" => {
            // A scarecrow looking at the house, in a little patch of one of
            // the kit's crops (a gourd needs stems, so not those), else wheat.
            let post = kit.wood(F::Fence, "minecraft:oak_fence", rng);
            let crops: Vec<&str> =
                kit.crops.iter().map(|c| c.as_str()).filter(|c| !matches!(*c, "minecraft:pumpkin" | "minecraft:melon")).collect();
            // Picked by position, so the scarecrow takes no extra draw.
            let crop = match crops.len() {
                0 => "minecraft:wheat[age=7]",
                n => crops[((crate::noise::hash01(c.x, c.y, 0x5c) * n as f32) as usize).min(n - 1)],
            };
            for (x, z) in RING {
                if rng.percent(70) {
                    p.force(x, z, -1, "minecraft:farmland[moisture=7]").await;
                    p.put(x, z, 0, crop).await;
                }
            }
            p.put(0, 0, 0, &post).await;
            p.put(0, 0, 1, "minecraft:hay_block").await;
            p.put(0, 0, 2, "minecraft:carved_pumpkin[facing=north]").await;
            p.put(-1, 0, 1, &post).await;
            p.put(1, 0, 1, &post).await;
        }
        "arbour" => {
            // A two-seat bench under a flowering arch, looking at the house, a
            // rose bush behind each post.
            let post = kit.wood(F::Fence, "minecraft:oak_fence", rng);
            let seat = kit.wood(F::Stairs, "minecraft:oak_stairs", rng);
            for x in [0, 1] {
                p.put(x, 0, 0, &format!("{seat}[facing=south]")).await;
            }
            for x in [-1, 2] {
                p.put(x, 0, 0, &post).await;
                p.put(x, 0, 1, &post).await;
                p.put(x, 1, 0, "minecraft:rose_bush[half=lower]").await;
                p.put(x, 1, 1, "minecraft:rose_bush[half=upper]").await;
            }
            for x in -1..=2 {
                p.put(x, 0, 2, "minecraft:flowering_azalea_leaves[persistent=true]").await;
            }
        }
        "fountain" => {
            // A sunken stone basin with a lantern on a post in the middle (no
            // spout: a water source above ground would flood the garden).
            let edge = kit.stone(F::Block, rng);
            let centre = kit.block(&[(MaterialRole::PrimaryStone, F::Chiseled), (MaterialRole::PrimaryStone, F::Block)], kit.theme.stone_accent, rng);
            let pillar = kit.stone(F::Wall, rng);
            for x in -2i32..=2 {
                for z in -2i32..=2 {
                    if x.abs() == 2 || z.abs() == 2 {
                        p.force(x, z, -1, &edge).await;
                    } else if (x, z) != (0, 0) {
                        p.force(x, z, -2, &edge).await;
                        p.force(x, z, -1, "minecraft:water").await;
                    }
                }
            }
            p.force(0, 0, -2, &edge).await;
            p.force(0, 0, -1, &centre).await;
            p.put(0, 0, 0, &pillar).await;
            p.put(0, 0, 1, "minecraft:lantern").await;
        }
        "pergola" => {
            // Four posts under a slatted roof hung with vines, a pot in the
            // shade, on a paved floor.
            let post = kit.wood(F::Fence, "minecraft:oak_fence", rng);
            let slab = kit.wood(F::Slab, "minecraft:oak_slab", rng);
            let floor = kit.stone(F::Block, rng);
            for x in -1..=1 {
                for z in -1..=1 {
                    p.force(x, z, -1, &floor).await;
                }
            }
            for (x, z) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
                for y in 0..=2 {
                    p.put(x, z, y, &post).await;
                }
            }
            for x in -1..=1 {
                for z in -1..=1 {
                    p.put(x, z, 3, &slab).await;
                }
            }
            p.put(0, 0, 0, "minecraft:decorated_pot").await;
            for (x, z) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                if rng.percent(70) {
                    p.put(x, z, 2, "minecraft:vine[up=true]").await;
                }
            }
        }
        "tsukubai" => {
            // A stone water basin brimming with water, a bamboo spout behind
            // it, a rock or a fern either side, on moss.
            for x in -1..=1 {
                for z in -1..=1 {
                    p.force(x, z, -1, "minecraft:moss_block").await;
                }
            }
            p.put(0, 0, 0, "minecraft:water_cauldron[level=3]").await;
            p.put(0, 1, 0, "minecraft:bamboo[age=1,leaves=none,stage=0]").await;
            p.put(0, 1, 1, "minecraft:bamboo[age=1,leaves=none,stage=0]").await;
            for x in [-1, 1] {
                if rng.percent(60) {
                    let rock = *rng.choose(kit.theme.rocks);
                    p.put(x, 0, 0, rock).await;
                } else {
                    p.put(x, 0, 0, "minecraft:fern").await;
                }
            }
        }
        "shrine" => {
            // A little shrine on a stone plinth facing the house: a wooden box
            // under a roof-material stair, a candle offered in front, moss behind.
            let plinth = kit.stone(F::Block, rng);
            let body = kit.block(&[(MaterialRole::WoodPillar, F::Block), (MaterialRole::PrimaryWood, F::Block)], "minecraft:stripped_dark_oak_wood", rng);
            let roof = kit.block(&[(MaterialRole::PrimaryRoof, F::Stairs), (MaterialRole::PrimaryWood, F::Stairs)], "minecraft:dark_oak_stairs", rng);
            p.put(0, 0, 0, &plinth).await;
            p.put(0, 0, 1, &body).await;
            p.put(0, 0, 2, &format!("{roof}[facing=south]")).await;
            p.put(0, -1, 0, "minecraft:white_candle[candles=2,lit=true]").await;
            p.force(0, 1, -1, "minecraft:moss_block").await;
        }
        "bamboo" => {
            // Three to five bamboo stalks of four to seven blocks.
            let around: Vec<Point2D> = (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| c + Point2D::new(dx, dz))).collect();
            let height_at = |q: Point2D| editor.world().get_ocean_floor_height_at(q);
            crate::generator::terrain::bamboo_clump(editor, c, &around, &height_at, rng).await;
        }
        "bench" => {
            // A two-seat stone bench looking at the house.
            let seat = kit.block(&[(MaterialRole::PrimaryStone, F::Stairs), (MaterialRole::SecondaryStone, F::Stairs)], "minecraft:stone_brick_stairs", rng);
            for x in [0, 1] {
                p.put(x, 0, 0, &format!("{seat}[facing=south]")).await;
            }
        }
        "stone_lantern" => {
            // A lantern on a stone post (a toro).
            let post = kit.stone(F::Wall, rng);
            p.put(0, 0, 0, &post).await;
            p.put(0, 0, 1, "minecraft:lantern").await;
        }
        // Plaza and park centrepieces: symmetric, built in world coordinates
        // from the theme.
        "roofed_well" => roofed_well(editor, c, h, kit.theme).await,
        "spout_fountain" => spout_fountain(editor, c, h, kit.theme).await,
        "lantern_basin" => lantern_basin(editor, c, h, 2, kit.theme).await,
        "spire" => spire(editor, c, h, true, kit.theme).await,
        "small_spire" => spire(editor, c, h, false, kit.theme).await,
        "lantern_monument" => lantern_monument(editor, c, h, kit.theme).await,
        _ => {
            log::warn!("unknown set piece {name}");
            return false;
        }
    }
    true
}

/// The eight cells round the centre.
/// 3×3 covered well centred at `c`; `h` is the first air cell above the paving.
/// The centre is a real water shaft dug into the ground, with a chain dropping
/// down the middle of it from the roof.
async fn roofed_well(editor: &Editor, c: Point2D, h: i32, theme: &Theme) {
    let fence = format!("minecraft:{}_fence", theme.wood);
    // The `chain` block was renamed to `iron_chain` when copper chains arrived in
    // 1.21.9+; the old id silently fails to place, so use the current one.
    let chain = "minecraft:iron_chain";
    /// How deep the water shaft is dug below the paving.
    const SHAFT_DEPTH: i32 = 5;
    let pave = h - 1; // the plaza paving surface y

    // Rim wall around the 8 edge cells (the centre stays open as the shaft).
    for dx in -1..=1 {
        for dz in -1..=1 {
            if dx == 0 && dz == 0 {
                continue;
            }
            put(editor, c.x + dx, h, c.y + dz, theme.wall).await;
        }
    }

    // Dig the centre hole and fill it with water, from the paving down. The
    // surrounding paving + ground walls keep it from draining.
    for y in (pave - SHAFT_DEPTH)..=pave {
        put_forced(editor, c.x, y, c.y, "minecraft:water").await;
    }

    // A chain drops down the middle: hung in air under the roof, then waterlogged
    // as it descends into the water so the shaft still reads as water around it.
    for y in h..=h + 2 {
        put_forced(editor, c.x, y, c.y, chain).await;
    }
    for y in (pave - SHAFT_DEPTH + 1)..=pave {
        put_forced(editor, c.x, y, c.y, &format!("{chain}[waterlogged=true]")).await;
    }

    // Corner posts up to the roof.
    for &(dx, dz) in &[(-1, -1), (1, -1), (-1, 1), (1, 1)] {
        put(editor, c.x + dx, h + 1, c.y + dz, &fence).await;
        put(editor, c.x + dx, h + 2, c.y + dz, &fence).await;
    }
    // 3×3 bottom-slab roof.
    let roof = format!("{}[type=bottom]", theme.slab);
    for dx in -1..=1 {
        for dz in -1..=1 {
            put(editor, c.x + dx, h + 3, c.y + dz, &roof).await;
        }
    }
}

/// 5×5 sunken fountain centred at `c` (`h` is the first air above the paving):
///
/// - a basin of water sunk into the paving round the centre (the eight cells at
///   distance 1, a stone floor under them), its surface at paving level;
/// - a kerb of worked stone in the paving course round it, capped with a slab
///   rim half a block above the square, with a carved pier and a lantern on
///   each corner;
/// - a centre column rising out of the water: a carved plinth, a slim wall-block
///   shaft and a slab bowl with a water source on top, which spills over the
///   bowl's four sides and falls into the basin.
///
/// Every block is forced: the plaza's grading leaves air in the cells above
/// the paving, and water (as light as air to the editor's density check)
/// would not replace it otherwise. The falling water is placed too, so the
/// spout shows in a render without the game's fluid ticks.
async fn spout_fountain(editor: &Editor, c: Point2D, h: i32, theme: &Theme) {
    let pave = h - 1;
    let rim = format!("{}[type=bottom]", theme.slab);
    let bowl = format!("{}[type=top]", theme.slab);
    let top = h + 3; // the spout's source block, on the bowl
    for dx in -2..=2i32 {
        for dz in -2..=2i32 {
            let (x, z) = (c.x + dx, c.y + dz);
            match dx.abs().max(dz.abs()) {
                2 => {
                    // Kerb in the paving course, slab rim (or a corner pier and
                    // lantern) on it.
                    put_forced(editor, x, pave, z, theme.stone).await;
                    if dx.abs() == 2 && dz.abs() == 2 {
                        put_forced(editor, x, h, z, theme.stone_accent).await;
                        put_forced(editor, x, h + 1, z, "minecraft:lantern").await;
                    } else {
                        put_forced(editor, x, h, z, &rim).await;
                    }
                }
                1 => {
                    // Basin: stone floor, water level with the paving, and the
                    // spout's falling water on the four sides of the column.
                    put_forced(editor, x, pave - 1, z, theme.stone).await;
                    put_forced(editor, x, pave, z, "minecraft:water").await;
                    if dx == 0 || dz == 0 {
                        for y in h..top {
                            put_forced(editor, x, y, z, "minecraft:water[level=8]").await;
                        }
                        put_forced(editor, x, top, z, "minecraft:water[level=1]").await;
                    } else {
                        put_forced(editor, x, h, z, "minecraft:air").await;
                    }
                }
                _ => {
                    // Column: footing under the water, carved plinth, wall
                    // shaft, slab bowl, spout.
                    put_forced(editor, x, pave - 1, z, theme.stone).await;
                    put_forced(editor, x, pave, z, theme.stone).await;
                    put_forced(editor, x, h, z, theme.stone_accent).await;
                    put_forced(editor, x, h + 1, z, theme.wall).await;
                    put_forced(editor, x, h + 2, z, &bowl).await;
                    put_forced(editor, x, top, z, "minecraft:water").await;
                }
            }
        }
    }
}

/// Stepped plinth + pillar + lantern. `wide` builds a 3×3 base, else a 1×1.
/// A tall spire: a stepped stone plinth, a slim worked-stone shaft, and a
/// slender finial of wall blocks tapering to a point. Walls render as a thin
/// central post, so the cap reads as a spike rather than a flat pillar — and
/// there's no light on top. `wide` squares get a broader 3×3 base, a socle
/// course, and a taller shaft than cramped ones.
async fn spire(editor: &Editor, c: Point2D, h: i32, wide: bool, theme: &Theme) {
    // Stepped plinth: a broad base, and (when there's room) a 1×1 accent socle
    // the shaft rises from.
    if wide {
        for dx in -1..=1 {
            for dz in -1..=1 {
                put(editor, c.x + dx, h, c.y + dz, theme.stone).await;
            }
        }
        put(editor, c.x, h + 1, c.y, theme.stone_accent).await;
    } else {
        put(editor, c.x, h, c.y, theme.stone).await;
    }

    // Slim shaft of worked stone, tall enough to be seen across the square.
    let shaft_base = if wide { h + 2 } else { h + 1 };
    let shaft_height = if wide { 3 } else { 2 };
    let shaft_top = shaft_base + shaft_height - 1;
    for y in shaft_base..=shaft_top {
        put(editor, c.x, y, c.y, theme.stone).await;
    }

    // Spire: an accent capital, then the shaft narrows into a slender needle of
    // wall blocks tapering to a point (a thin post, not a full column).
    put(editor, c.x, shaft_top + 1, c.y, theme.stone_accent).await;
    let spire_height = 2;
    for i in 1..=spire_height {
        put(editor, c.x, shaft_top + 1 + i, c.y, theme.wall).await;
    }
}

/// A walled fountain pool of half-width `r` with a central lantern pillar. Every
/// water cell is ringed by the wall or the pillar, so the pool can't spill.
async fn lantern_basin(editor: &Editor, c: Point2D, h: i32, r: i32, theme: &Theme) {
    for dx in -r..=r {
        for dz in -r..=r {
            let (x, z) = (c.x + dx, c.y + dz);
            let cheb = dx.abs().max(dz.abs());
            if cheb == r {
                put(editor, x, h, z, theme.wall).await;
            } else if dx == 0 && dz == 0 {
                put(editor, x, h, z, theme.stone).await;
                put(editor, x, h + 1, z, "minecraft:lantern").await;
            } else {
                put_forced(editor, x, h, z, "minecraft:water").await;
            }
        }
    }
}

/// A small stone monument: plinth, pillar, and a lantern on top.
async fn lantern_monument(editor: &Editor, c: Point2D, h: i32, theme: &Theme) {
    put(editor, c.x, h, c.y, theme.stone).await;
    put(editor, c.x, h + 1, c.y, theme.stone_accent).await;
    put(editor, c.x, h + 2, c.y, theme.wall).await;
    put(editor, c.x, h + 3, c.y, "minecraft:lantern").await;
}

const RING: [(i32, i32); 8] = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];

/// A feature being built: its centre, ground height and turn.
struct Piece<'a> {
    editor: &'a Editor,
    c: Point2D,
    h: i32,
    turns: u8,
}

impl Piece<'_> {
    /// Place `id` at `(x, z)` from the centre, `y` above the ground, unless
    /// something is there already.
    async fn put(&self, x: i32, z: i32, y: i32, id: &str) {
        self.place(x, z, y, id, false).await;
    }

    /// Place `id` over whatever is there (ground included).
    async fn force(&self, x: i32, z: i32, y: i32, id: &str) {
        self.place(x, z, y, id, true).await;
    }

    async fn place(&self, x: i32, z: i32, y: i32, id: &str, force: bool) {
        let q = self.c + rotate(Point2D::new(x, z), self.turns);
        let Some(block) = string_to_block(&rotate_states(id, self.turns)) else {
            log::warn!("set piece: bad block {id}");
            return;
        };
        let at = Point3D::new(q.x, self.h + y, q.y);
        if force {
            self.editor.place_block_forced(&block, at).await;
        } else {
            self.editor.place_block(&block, at).await;
        }
    }
}

/// Quarter turns clockwise (seen from above) that take north onto `dir`.
fn turns_from_north(dir: Point2D) -> u8 {
    match (dir.x, dir.y) {
        (1, 0) => 1,
        (0, 1) => 2,
        (-1, 0) => 3,
        _ => 0,
    }
}

/// `p` turned `turns` quarter turns clockwise about the origin.
fn rotate(p: Point2D, turns: u8) -> Point2D {
    match turns % 4 {
        1 => Point2D::new(-p.y, p.x),
        2 => Point2D::new(-p.x, -p.y),
        3 => Point2D::new(p.y, -p.x),
        _ => p,
    }
}

const SIDES: [&str; 4] = ["north", "east", "south", "west"];

fn turn_side(side: &str, turns: u8) -> Option<&'static str> {
    SIDES.iter().position(|s| *s == side).map(|i| SIDES[(i + turns as usize) % 4])
}

/// Turn the sided states of `id` (`facing`, `axis`, and side flags such as a
/// vine's `north=true`) by `turns` quarter turns clockwise.
fn rotate_states(id: &str, turns: u8) -> String {
    if turns % 4 == 0 {
        return id.to_string();
    }
    let Some(open) = id.find('[') else { return id.to_string() };
    let (name, rest) = id.split_at(open);
    let inner = rest.trim_start_matches('[').trim_end_matches(']');
    let states: Vec<String> = inner
        .split(',')
        .map(|kv| {
            let Some((k, v)) = kv.split_once('=') else { return kv.to_string() };
            let (k, v) = (k.trim(), v.trim());
            if k == "facing" {
                if let Some(t) = turn_side(v, turns) {
                    return format!("facing={t}");
                }
            } else if k == "axis" && turns % 2 == 1 && (v == "x" || v == "z") {
                return format!("axis={}", if v == "x" { "z" } else { "x" });
            } else if let Some(t) = turn_side(k, turns) {
                return format!("{t}={v}");
            }
            format!("{k}={v}")
        })
        .collect();
    format!("{name}[{}]", states.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_turns_offsets_and_states() {
        // North onto east: one clockwise quarter turn.
        assert_eq!(turns_from_north(Point2D::new(1, 0)), 1);
        assert_eq!(rotate(Point2D::new(0, -1), 1), Point2D::new(1, 0));
        assert_eq!(rotate(Point2D::new(1, 0), 1), Point2D::new(0, 1));
        assert_eq!(rotate_states("minecraft:oak_stairs[facing=south]", 1), "minecraft:oak_stairs[facing=west]");
        assert_eq!(rotate_states("minecraft:vine[north=true]", 2), "minecraft:vine[south=true]");
        assert_eq!(rotate_states("minecraft:oak_log[axis=x]", 3), "minecraft:oak_log[axis=z]");
        assert_eq!(rotate_states("minecraft:lantern", 1), "minecraft:lantern");
    }

    /// The plaza fountain's water survives the air the plaza's grading leaves
    /// above the paving (water was once placed unforced and lost to it).
    #[tokio::test]
    async fn spout_fountain_keeps_its_water_over_cleared_air() {
        use crate::editor::World;
        use crate::geometry::Rect3D;

        let world = World::synthetic(Rect3D::from_points(Point3D::new(0, 0, 0), Point3D::new(31, 127, 31)), 64);
        let editor = world.get_offline_editor();
        let theme = Theme::for_culture(crate::generator::buildings_v2::Culture::Medieval);
        let (c, h) = (Point2D::new(16, 16), 64);
        // What a graded plaza leaves: paving at h - 1, placed air above it.
        for dx in -2..=2 {
            for dz in -2..=2 {
                put_forced(&editor, c.x + dx, h - 1, c.y + dz, theme.pave).await;
                for y in h..h + 5 {
                    put_forced(&editor, c.x + dx, y, c.y + dz, "minecraft:air").await;
                }
            }
        }
        build(&editor, "spout_fountain", c, h, Point2D::new(0, -1), &Kit::from_theme(&theme), &mut RNG::new(0)).await;

        let id = |dx: i32, y: i32, dz: i32| {
            editor.get_cached_block(Point3D::new(c.x + dx, y, c.y + dz)).map(|b| b.id.as_str().to_string()).unwrap_or_default()
        };
        for (dx, dz) in RING {
            assert_eq!(id(dx, h - 1, dz), "minecraft:water", "basin cell ({dx}, {dz})");
            assert_ne!(id(dx, h - 2, dz), "minecraft:air", "basin floor ({dx}, {dz})");
        }
        assert_eq!(id(0, h + 3, 0), "minecraft:water", "spout");
        assert_eq!(id(0, h + 1, -1), "minecraft:water", "falling water");
        // Walled in: every rim cell is solid at the water's level.
        for d in -2..=2 {
            for (dx, dz) in [(d, -2), (d, 2), (-2, d), (2, d)] {
                assert_eq!(id(dx, h - 1, dz), theme.stone, "kerb ({dx}, {dz})");
            }
        }
    }

    #[test]
    fn every_culture_style_names_real_features() {
        for c in ["medieval", "desert", "japanese"] {
            let style: super::super::garden_style::GardenStyle =
                crate::data::load_yaml(&format!("gardens/{c}.yaml")).expect("style loads");
            style.check().expect("features exist");
        }
    }
}

//! Wall infill: the block fill for the non-opening panels of each segment.
//! Runs before the timber frame and openings so both can overwrite it.

use crate::editor::Editor;
use crate::generator::data::LoadedData;
use crate::generator::materials::{MaterialPlacer, MaterialRole, Palette, Placer};
use crate::geometry::{Point2D, Point3D};
use crate::minecraft::BlockForm;
use crate::noise::RNG;

use super::super::pipeline::BuildCtx;
use super::segments::{WallSegment, WallSegments, is_inside_opening, segment_cells};

/// A wall infill pattern that controls what blocks are placed in wall panels.
pub enum WallInfill {
    /// Single material fills every cell.
    Solid,
    /// PrimaryStone for most of the wall, SecondaryStone on the bottom row.
    StoneBase,
    /// Japanese: PrimaryWall (white plaster) panels over a PrimaryWood
    /// (timber) baseboard, divided by evenly spaced vertical PrimaryWood beams
    /// so the white panels read as 2–4 blocks wide. On a paper run (see
    /// [`place_wall_infill`]) each panel cell is a shelf of the frame's wood holding
    /// three white banners (none on the bottom row), open to the outside and standing a block out
    /// from the wall line, backed in the wall line by a second one open to
    /// the inside, post to post and floor to
    /// ceiling, with no beams or baseboard: a shoji wall.
    TimberPanels,
}

/// Interior beam cell indices for a wall run of `len` cells, dividing it into
/// white panels 2–4 cells wide, as symmetric as possible. Returns an empty list
/// for short runs (≤ 4 cells), which stay a single panel.
fn beam_indices(len: usize) -> Vec<usize> {
    if len < 5 {
        return Vec::new();
    }

    // Pick the beam count whose panels are closest to 3 wide while every panel
    // stays within [2, 4].
    let mut best: Option<(i32, usize)> = None;
    for k in 1..len {
        let panels = k + 1;
        let cells = len - k;
        let min_w = cells / panels;
        let max_w = if cells % panels == 0 { min_w } else { min_w + 1 };
        if min_w < 2 {
            break; // panels too narrow; more beams only makes it worse
        }
        if max_w > 4 {
            continue; // panels too wide; need more beams
        }
        let score = (cells as i32 - 3 * panels as i32).abs();
        if best.map_or(true, |(s, _)| score < s) {
            best = Some((score, k));
        }
    }
    let k = match best {
        Some((_, k)) => k,
        None => return Vec::new(),
    };

    // Distribute panel widths evenly, biasing the wider panels toward the centre
    // so the run stays symmetric.
    let panels = k + 1;
    let base = (len - k) / panels;
    let extra = (len - k) % panels;
    let mut widths = vec![base; panels];
    let start = (panels - extra) / 2;
    for w in widths.iter_mut().skip(start).take(extra) {
        *w += 1;
    }

    let mut indices = Vec::with_capacity(k);
    let mut pos = 0usize;
    for w in widths.iter().take(panels - 1) {
        pos += w; // end of this panel
        indices.push(pos); // the beam cell
        pos += 1; // step past the beam
    }
    indices
}

impl WallInfill {
    async fn fill_segment(
        &self,
        editor: &Editor,
        seg: &WallSegment,
        cells: &[Point2D],
        data: &LoadedData,
        palette: &Palette,
        rng: &mut RNG,
        paper: bool,
    ) {
        match self {
            WallInfill::Solid => {
                let material_id = palette
                    .get_material(MaterialRole::PrimaryWall)
                    .expect("No primary wall material")
                    .clone();
                let mut placer_rng = rng.derive();
                let mut placer = MaterialPlacer::new(
                    Placer::new(&data.materials, &mut placer_rng),
                    material_id,
                );

                for (idx, cell) in cells.iter().enumerate() {
                    for ry in seg.infill_rows() {
                        if is_inside_opening(&seg.openings, idx as u32, ry) {
                            continue;
                        }
                        let y = seg.base_y + ry as i32;
                        placer.place_block(
                            editor,
                            Point3D::new(cell.x, y, cell.y),
                            BlockForm::Block,
                            None,
                            None,
                        ).await;
                    }
                }
            }
            WallInfill::StoneBase => {
                let primary_id = palette
                    .get_material(MaterialRole::PrimaryStone)
                    .expect("No primary stone material")
                    .clone();
                let secondary_id = palette
                    .get_material(MaterialRole::SecondaryStone)
                    .unwrap_or_else(|| palette.get_material(MaterialRole::PrimaryStone).expect("No stone material"))
                    .clone();
                let mut placer_rng = rng.derive();
                let mut secondary_rng = placer_rng.derive();
                let mut primary = MaterialPlacer::new(
                    Placer::new(&data.materials, &mut placer_rng),
                    primary_id,
                );
                let mut secondary = MaterialPlacer::new(
                    Placer::new(&data.materials, &mut secondary_rng),
                    secondary_id,
                );

                for (idx, cell) in cells.iter().enumerate() {
                    for ry in seg.infill_rows() {
                        if is_inside_opening(&seg.openings, idx as u32, ry) {
                            continue;
                        }
                        let y = seg.base_y + ry as i32;
                        let placer = if ry == 0 { &mut secondary } else { &mut primary };
                        placer.place_block(
                            editor,
                            Point3D::new(cell.x, y, cell.y),
                            BlockForm::Block,
                            None,
                            None,
                        ).await;
                    }
                }
            }
            WallInfill::TimberPanels => {
                // Paper panels are shelves of the frame's wood (dark oak
                // when that wood has no shelf), full of white banners.
                let white_id = if paper {
                    palette
                        .get_material(MaterialRole::PrimaryWood)
                        .filter(|id| data.materials.get(*id).is_some_and(|m| m.has_form(&BlockForm::Shelf)))
                        .cloned()
                        .unwrap_or_else(|| crate::generator::materials::MaterialId::new("dark_oak_planks".to_string()))
                } else {
                    palette
                        .get_material(MaterialRole::PrimaryWall)
                        .expect("No primary wall material")
                        .clone()
                };
                // A paper panel is a shelf open to the outside with
                // three white banners standing in it: dark lattice, white
                // panes.
                let paper_state: std::collections::HashMap<String, String> =
                    [("facing".to_string(), (-seg.facing).to_string())].into_iter().collect();
                let inner_state: std::collections::HashMap<String, String> =
                    [("facing".to_string(), seg.facing.to_string())].into_iter().collect();
                let paper_items = "{Items:[{Slot:0b,id:\"minecraft:white_banner\",Count:1b},{Slot:1b,id:\"minecraft:white_banner\",Count:1b},{Slot:2b,id:\"minecraft:white_banner\",Count:1b}]}".to_string();
                let wood_id = palette
                    .get_material(MaterialRole::PrimaryWood)
                    .expect("No primary wood material")
                    .clone();
                let mut white_rng = rng.derive();
                let mut wood_rng = white_rng.derive();
                let mut white = MaterialPlacer::new(
                    Placer::new(&data.materials, &mut white_rng),
                    white_id,
                );
                let mut wood = MaterialPlacer::new(
                    Placer::new(&data.materials, &mut wood_rng),
                    wood_id,
                );

                // Paper spans post to post: no beams breaking it up.
                let beams: crate::util::HashSet<usize> =
                    if paper { Default::default() } else { beam_indices(cells.len()).into_iter().collect() };
                // Wood baseboard only on plaster on the ground floor; upper
                // floors get beams over white with no timber sill, and paper
                // runs go all the way down to the floor.
                let baseboard = seg.floor == 0 && !paper;

                for (idx, cell) in cells.iter().enumerate() {
                    let is_beam = beams.contains(&idx);
                    for ry in seg.infill_rows() {
                        if is_inside_opening(&seg.openings, idx as u32, ry) {
                            continue;
                        }
                        let y = seg.base_y + ry as i32;
                        // Wood baseboard on the ground floor row + the vertical
                        // beams; white panels everywhere else.
                        let at = Point3D::new(cell.x, y, cell.y);
                        if (ry == 0 && baseboard) || is_beam {
                            wood.place_block(editor, at, BlockForm::Block, None, None).await;
                        } else if paper {
                            // The bottom row is bare wood, a kickboard: no
                            // banners in its shelves.
                            let items = (ry > 0).then_some(&paper_items);
                            // Standing a block out from the wall line, in
                            // front of the posts.
                            // Not in front of the corner posts at the ends.
                            if idx > 0 && idx + 1 < cells.len() {
                                let out: Point2D = (-seg.facing).into();
                                let front = Point3D::new(cell.x + out.x, y, cell.y + out.y);
                                white.place_block(editor, front, BlockForm::Shelf, Some(&paper_state), items).await;
                            }
                            // Behind it, in the wall line, a second shelf
                            // facing in: paper seen from inside too.
                            white.place_block(editor, at, BlockForm::Shelf, Some(&inner_state), items).await;
                        } else {
                            white.place_block(editor, at, BlockForm::Block, None, None).await;
                        }
                    }
                }
            }
        }
    }
}

/// Place wall infill blocks for all segments. Should be called BEFORE
/// place_frame and openings so the frame and openings can overwrite.
/// Accepts separate infill patterns for the ground floor and upper floors.
/// Paper segments ([`WallSegment::paper`]) fill their `TimberPanels` with paper.
pub async fn place_wall_infill(
    ctx: &mut BuildCtx<'_>,
    wall_segs: &WallSegments,
    ground_infill: &WallInfill,
    upper_infill: &WallInfill,
) {
    let editor: &Editor = &*ctx.editor;
    let data = ctx.data;
    let palette = ctx.palette;
    let rng = &mut *ctx.rng;

    for seg in &wall_segs.segments {
        let cells = segment_cells(seg);
        let infill = if seg.floor == 0 { ground_infill } else { upper_infill };
        infill.fill_segment(editor, seg, &cells, data, palette, rng, seg.paper).await;
    }
}

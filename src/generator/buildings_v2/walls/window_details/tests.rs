use super::*;
use crate::editor::Editor;
use crate::generator::buildings_v2::door_ramp::{place_door_ramps, plan_door_ramps_from_world};
use crate::generator::buildings_v2::exterior::banner_cells;
use crate::generator::buildings_v2::footprint::{merge::outline_from_rects, Footprint};
use crate::generator::buildings_v2::walls::{build_segments, DoorStyle, WindowStyle};
use crate::generator::data::LoadedData;
use crate::geometry::{Rect2D, Rect3D};
use crate::noise::RNG;

const GROUND: i32 = 64;
const SIDES: [Cardinal; 4] = [Cardinal::North, Cardinal::East, Cardinal::South, Cardinal::West];

/// A 12x12 house with its corner at (12, 12) on flat ground.
struct House {
    editor: Editor,
    footprint: Footprint,
    frame: Frame,
    walls: WallSegments,
}

fn house(floors: u32) -> House {
    let rects = vec![Rect2D::from_points(Point2D::new(12, 12), Point2D::new(23, 23))];
    let footprint = Footprint::new(outline_from_rects(&rects), rects);
    let frame = Frame::new(footprint.clone(), GROUND, vec![floors], 3);
    let walls = build_segments(&frame);
    let area = Rect3D::from_points(Point3D::new(0, 0, 0), Point3D::new(35, 127, 35));
    House { editor: World::synthetic(area, GROUND).get_offline_editor(), footprint, frame, walls }
}

fn window(offset: u32) -> Opening {
    Opening { kind: OpeningKind::Window(WindowStyle::Decorated), offset, width: 1, height: 2, y_offset: 1 }
}

fn door(offset: u32) -> Opening {
    Opening { kind: OpeningKind::Door(DoorStyle::Single), offset, width: 1, height: 2, y_offset: 0 }
}

impl House {
    /// Cut `openings` into the wall facing out to `side` on `floor`.
    fn open(&mut self, side: Cardinal, floor: u32, openings: Vec<Opening>) {
        self.walls.segments.iter_mut().find(|s| s.facing == -side && s.floor == floor).expect("wall").openings = openings;
    }

    /// The cell `out` blocks outside wall cell `i` of the wall facing `side`.
    fn outside(&self, side: Cardinal, floor: u32, i: usize, out: i32) -> Point2D {
        let seg = self.walls.segments.iter().find(|s| s.facing == -side && s.floor == floor).expect("wall");
        segment_cells(seg)[i] + Point2D::from(side) * out
    }

    fn set_ground(&mut self, cells: impl IntoIterator<Item = Point2D>, y: i32) {
        self.editor.world_mut().set_heights(&cells.into_iter().map(|p| p.add_y(y)).collect());
    }

    async fn detail(&mut self, details: WindowDetails, banners: &[Point3D]) -> WindowPieces {
        let data = LoadedData::load().expect("data");
        let palette = data.palettes[&Culture::Medieval.palette_id()].clone();
        let ramps = plan_door_ramps_from_world(&self.walls, &self.footprint, self.editor.world());
        let mut rng = RNG::new(7);
        let mut ctx = BuildCtx::new(&mut self.editor, &data, &palette, &mut rng);
        place_window_details(&mut ctx, &self.frame, &self.walls, &ramps, banners, details, Culture::Medieval).await
    }

    fn id(&self, p: Point2D, y: i32) -> String {
        self.editor.placed_block(p.add_y(y)).map(|b| b.id.as_str().to_string()).unwrap_or_default()
    }

    fn facing(&self, p: Point2D, y: i32) -> String {
        self.editor.placed_block(p.add_y(y)).and_then(|b| b.state).and_then(|s| s.get("facing").cloned()).unwrap_or_default()
    }

    fn placed(&self) -> usize {
        self.editor.placed_blocks().len()
    }
}

#[tokio::test]
async fn pieces_face_away_from_every_wall() {
    for side in SIDES {
        let mut h = house(2);
        h.open(side, 1, vec![window(5)]);
        h.detail(WindowDetails::Shutters, &[]).await;
        let y = h.frame.floor_y(1);
        assert_eq!(h.placed(), 4, "{side:?}: a two-high shutter either side");
        for i in [4, 6] {
            let p = h.outside(side, 1, i, 1);
            assert!(h.id(p, y + 1).ends_with("_trapdoor") && h.id(p, y + 2).ends_with("_trapdoor"), "{side:?}");
            assert_eq!(h.facing(p, y + 1), side.to_string(), "a shutter's leaf lies against the wall");
        }

        let mut h = house(2);
        h.open(side, 1, vec![window(5)]);
        h.detail(WindowDetails::Sills, &[]).await;
        assert_eq!(h.placed(), 3, "{side:?}: a sill a cell wider each side");
        assert_eq!(h.facing(h.outside(side, 1, 5, 1), y), (-side).to_string());

        let mut h = house(2);
        h.open(side, 1, vec![window(5)]);
        h.detail(WindowDetails::Hoods, &[]).await;
        assert_eq!(h.placed(), 3, "{side:?}: a hood a cell wider each side");
        assert_eq!(h.facing(h.outside(side, 1, 5, 1), y + 3), (-side).to_string());

        let mut h = house(2);
        h.open(side, 1, vec![window(5)]);
        h.detail(WindowDetails::FlowerBoxes, &[]).await;
        assert_eq!(h.placed(), 3, "{side:?}: a box's front and two ends");
        assert_eq!(h.facing(h.outside(side, 1, 5, 2), y), side.to_string());
    }
}

#[tokio::test]
async fn nothing_covers_an_opening() {
    let kinds = [WindowDetails::Shutters, WindowDetails::Sills, WindowDetails::FlowerBoxes, WindowDetails::Hoods];
    for details in kinds {
        let mut h = house(2);
        for side in SIDES {
            h.open(side, 0, vec![door(5), window(3), window(7), window(9)]);
            h.open(side, 1, vec![window(2), window(4), window(8)]);
        }
        let pieces = h.detail(details, &[]).await;
        plant_window_boxes(&h.editor, &pieces, true).await;
        for (seg, o) in h.walls.doors().chain(h.walls.windows()) {
            // A plant in a flower box does stand in front of the glass.
            let is_plant = |p: Point3D| pieces.boxes.iter().any(|&(soil, _)| soil + Point3D::new(0, 1, 0) == p);
            for i in o.offset..o.offset + o.width {
                let front = segment_cells(seg)[i as usize] + Point2D::from(-seg.facing);
                for y in 0..o.height {
                    let at = front.add_y(seg.base_y + (o.y_offset + y) as i32);
                    assert!(h.editor.placed_block(at).is_none() || is_plant(at), "{details:?} covers an opening at {at:?}");
                }
            }
        }
    }
}

#[tokio::test]
async fn windows_one_cell_apart_match() {
    // Shutters share the one in the gap.
    let mut h = house(2);
    h.open(Cardinal::South, 1, vec![window(4), window(6)]);
    h.detail(WindowDetails::Shutters, &[]).await;
    let y = h.frame.floor_y(1);
    for i in [3, 5, 7] {
        assert!(h.id(h.outside(Cardinal::South, 1, i, 1), y + 1).ends_with("_trapdoor"), "shutter at {i}");
    }
    assert_eq!(h.placed(), 6);

    // One box runs on under both.
    let mut h = house(2);
    h.open(Cardinal::South, 1, vec![window(4), window(6)]);
    let pieces = h.detail(WindowDetails::FlowerBoxes, &[]).await;
    assert_eq!(pieces.boxes.len(), 3);
    assert_eq!(h.placed(), 5, "three front leaves and two ends");

    // One sill runs on under both.
    let mut h = house(2);
    h.open(Cardinal::South, 1, vec![window(4), window(6)]);
    h.detail(WindowDetails::Sills, &[]).await;
    assert_eq!(h.placed(), 5);
}

#[tokio::test]
async fn ground_floor_boxes_need_level_ground() {
    for (dy, built) in [(-2, false), (-1, false), (0, true), (1, false)] {
        let mut h = house(1);
        h.open(Cardinal::South, 0, vec![window(5)]);
        // One cell of the box's front off level is enough to refuse it.
        let cell = h.outside(Cardinal::South, 0, 5, 2);
        h.set_ground([cell], GROUND + dy);
        let pieces = h.detail(WindowDetails::FlowerBoxes, &[]).await;
        assert_eq!(pieces.boxes.len(), usize::from(built), "ground {dy:+}");
        assert_eq!(h.placed(), if built { 3 } else { 0 }, "ground {dy:+}");
        // Soil, front and both ends are claimed for the house.
        assert_eq!(pieces.ground_cells.len(), if built { 4 } else { 0 });
    }
}

#[tokio::test]
async fn ground_floor_sills_never_float_or_stand_as_steps() {
    for dy in [-3, 0] {
        let mut h = house(1);
        h.open(Cardinal::South, 0, vec![window(5)]);
        let around: Vec<Point2D> = (3..8).map(|i| h.outside(Cardinal::South, 0, i, 1)).collect();
        h.set_ground(around, GROUND + dy);
        h.detail(WindowDetails::Sills, &[]).await;
        assert_eq!(h.placed(), 0, "ground {dy:+}");
    }
}

#[tokio::test]
async fn shutters_keep_out_of_higher_ground() {
    let mut h = house(1);
    h.open(Cardinal::South, 0, vec![window(5)]);
    let blocked = h.outside(Cardinal::South, 0, 4, 1);
    h.set_ground([blocked], GROUND + 2);
    h.detail(WindowDetails::Shutters, &[]).await;
    assert_eq!(h.placed(), 0, "no lone shutter on the free side either");
}

/// A door whose ground lies `dy` off the sill, windows two cells either side.
#[tokio::test]
async fn door_ramps_stay_clear() {
    let kinds = [WindowDetails::Shutters, WindowDetails::FlowerBoxes, WindowDetails::Hoods];
    for dy in [-3, -1, 1, 3] {
        for details in kinds {
            let mut h = house(2);
            h.open(Cardinal::South, 0, vec![door(5), window(3), window(7), window(9)]);
            h.open(Cardinal::South, 1, vec![window(3), window(7), window(9)]);
            let around: Vec<Point2D> = (0..36).flat_map(|x| (24..36).map(move |z| Point2D::new(x, z))).collect();
            // `set_heights` moves the surface the ramps are planned on too.
            h.set_ground(around, GROUND + dy);
            let ramps = plan_door_ramps_from_world(&h.walls, &h.footprint, h.editor.world());
            assert_eq!(ramps.len(), 1, "ground {dy:+} needs a ramp");

            let pieces = h.detail(details, &[]).await;
            let before: HashSet<Point3D> = h.editor.placed_blocks().into_iter().map(|(p, _)| p).chain(pieces.boxes.iter().map(|b| b.0)).collect();
            let steps = ramps[0].steps.iter().map(|s| (s.cell, s.y + 1));
            for (cell, feet) in steps.chain([(ramps[0].landing_cell, ramps[0].landing_y)]) {
                for y in feet..feet + 2 {
                    assert!(!before.contains(&cell.add_y(y)), "{details:?}, ground {dy:+}: blocks the ramp at {cell:?} y {y}");
                }
            }

            // And building the ramp takes none of the pieces back out.
            let data = LoadedData::load().expect("data");
            let palette = data.palettes[&Culture::Medieval.palette_id()].clone();
            let mut rng = RNG::new(7);
            let old = h.editor.placed_blocks();
            place_door_ramps(&mut BuildCtx::new(&mut h.editor, &data, &palette, &mut rng), &ramps).await;
            for (p, b) in old {
                assert_eq!(h.editor.placed_block(p).map(|n| n.id), Some(b.id), "{details:?}, ground {dy:+}: ramp cuts into a piece at {p:?}");
            }
        }
    }
}

#[tokio::test]
async fn family_banners_keep_their_cells() {
    let mut h = house(1);
    h.open(Cardinal::South, 0, vec![door(5), window(7)]);
    let banners = banner_cells(&h.walls);
    assert_eq!(banners.len(), 2);
    let pieces = h.detail(WindowDetails::Shutters, &banners).await;
    assert_eq!(h.placed(), 0, "both shutters or neither");
    assert!(pieces.ground_cells.is_empty());

    // Without banners the same window gets its pair.
    let mut h = house(1);
    h.open(Cardinal::South, 0, vec![door(5), window(7)]);
    h.detail(WindowDetails::Shutters, &[]).await;
    assert_eq!(h.placed(), 4);
}

#[tokio::test]
async fn nothing_reaches_into_a_neighbour() {
    let mut h = house(2);
    h.open(Cardinal::South, 1, vec![window(5)]);
    let cell = h.outside(Cardinal::South, 1, 5, 2);
    let id = h.editor.world_mut().new_building_id();
    h.editor.world_mut().claim(cell, BuildClaim::Building(id));
    let pieces = h.detail(WindowDetails::FlowerBoxes, &[]).await;
    assert!(pieces.boxes.is_empty() && h.placed() == 0);
}

#[tokio::test]
async fn untended_boxes_lose_their_plants() {
    for tends in [true, false] {
        let mut h = house(2);
        h.open(Cardinal::South, 0, vec![window(5)]);
        h.open(Cardinal::South, 1, vec![window(5)]);
        let pieces = h.detail(WindowDetails::FlowerBoxes, &[]).await;
        plant_window_boxes(&h.editor, &pieces, tends).await;
        let p = h.outside(Cardinal::South, 0, 5, 1);
        assert!(h.id(p, GROUND).ends_with("coarse_dirt"));
        assert_eq!(h.editor.placed_block(p.add_y(GROUND + 1)).is_some(), tends);
        // Upstairs, right above, the soil goes too.
        let up = h.outside(Cardinal::South, 1, 5, 1).add_y(h.frame.floor_y(1));
        assert_eq!(h.editor.placed_block(up).is_some(), tends);
    }
}

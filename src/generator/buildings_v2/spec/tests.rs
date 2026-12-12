use super::*;
use crate::editor::World;
use crate::generator::buildings_v2::roof::gable::GablePitch;
use crate::generator::buildings_v2::roof::hipped::HippedPitch;
use crate::generator::buildings_v2::showcase::{house_context, house_footprint};
use crate::generator::buildings_v2::{build_house, BuildCtx, HouseSeed};
use crate::generator::data::LoadedData;
use crate::geometry::{Rect2D, Rect3D};
use crate::noise::RNG;

const CELL: i32 = 48;
const MARGIN: i32 = 6;
const GROUND_Y: i32 = 64;

fn plot_bounds() -> Rect2D {
    Rect2D::from_points(Point2D::new(MARGIN, MARGIN), Point2D::new(CELL - 1 - MARGIN, CELL - 1 - MARGIN))
}

/// Build one house the way `--houses` does and return it with its spec.
async fn build_with_spec(
    data: &LoadedData,
    culture: Culture,
    size: SizeClass,
    roof: RoofStyle,
    seed: HouseSeed,
) -> Option<(HouseOutput, HouseSpec)> {
    let build_area = Rect3D::from_points(Point3D::new(0, 0, 0), Point3D::new(CELL - 1, 159, CELL - 1));
    let world = World::synthetic(build_area, GROUND_Y);
    let world_origin = world.build_area.origin;
    let mut editor = world.get_offline_editor();
    let palette = data.palettes.get(&culture.palette_id()).expect("palette").clone();
    let footprint = house_footprint(None, plot_bounds(), size, culture, seed).expect("ok")?;
    let bctx = house_context(culture, size, roof, seed);
    let mut rng = RNG::new(seed.0);
    let mut ctx = BuildCtx::new(&mut editor, data, &palette, &mut rng);
    let house = build_house(&mut ctx, footprint, &bctx, plot_bounds()).await.expect("invariants hold");
    let picks = PalettePicks::base(culture.palette_id());
    let spec = HouseSpec::resolved(&bctx, &house, &palette, &picks, plot_bounds().min(), world_origin);
    Some((house, spec))
}

#[test]
fn footprints_turn_to_face_the_road() {
    // An L: 4x3 core, a 2x2 wing south of its east end, front south.
    let fp = [
        RectSpec { x: 0, z: 0, w: 4, h: 3, floors: Some(2) },
        RectSpec { x: 2, z: 3, w: 2, h: 2, floors: Some(1) },
    ];
    assert_eq!(rotate_footprint(&fp, Cardinal::South, Cardinal::South), fp.to_vec());
    // A quarter turn clockwise: south faces west, the wing goes west of
    // the core's south end; floors stay with their rect.
    assert_eq!(
        rotate_footprint(&fp, Cardinal::South, Cardinal::West),
        vec![
            RectSpec { x: 2, z: 0, w: 3, h: 4, floors: Some(2) },
            RectSpec { x: 0, z: 2, w: 2, h: 2, floors: Some(1) },
        ],
    );
    // Turned all the way round, then back again.
    let north = rotate_footprint(&fp, Cardinal::South, Cardinal::North);
    assert_eq!(north[1], RectSpec { x: 0, z: 0, w: 2, h: 2, floors: Some(1) });
    assert_eq!(north[0], RectSpec { x: 0, z: 2, w: 4, h: 3, floors: Some(2) });
    assert_eq!(rotate_footprint(&north, Cardinal::North, Cardinal::South), fp.to_vec());
}

#[test]
fn site_origin_anchors_inside_the_build_area_only() {
    let area = Rect2D::new(Point2D::new(-100, 50), Point2D::new(200, 100));
    let at = |origin: Option<[i32; 2]>, footprint: Option<Vec<RectSpec>>| HouseSpec {
        site: origin.map(|o| SiteSpec { origin: Some(o), ..Default::default() }),
        footprint,
        ..Default::default()
    };
    assert_eq!(at(None, None).anchor(area), Ok(None));
    // Open footprint: the origin itself, build-area local.
    assert_eq!(at(Some([-90, 60]), None).anchor(area), Ok(Some(Point2D::new(10, 10))));
    // Pinned footprint: the middle of its bounds.
    let fp = vec![RectSpec { x: 0, z: 0, w: 8, h: 6, floors: None }, RectSpec { x: 8, z: 0, w: 4, h: 4, floors: None }];
    assert_eq!(at(Some([-90, 60]), Some(fp)).anchor(area), Ok(Some(Point2D::new(16, 13))));
    // `--houses` writes flat-world origins: outside, so a note, not an anchor.
    assert!(at(Some([102, 6]), None).anchor(area).is_err());
}

#[test]
fn a_dropped_cellar_is_noted() {
    let asked = HouseSpec { cellar: Some(CellarSpec::Themed { theme: "wine".into() }), ..Default::default() };
    let without = HouseSpec { cellar: Some(CellarSpec::Built(false)), ..Default::default() };
    let with = HouseSpec { cellar: Some(CellarSpec::Themed { theme: "wine".into() }), ..Default::default() };
    assert!(dropped_cellar(&asked, &without).is_some());
    assert!(dropped_cellar(&asked, &with).is_none());
    assert!(dropped_cellar(&HouseSpec::default(), &without).is_none());
}

#[test]
fn style_keys_are_snake_case() {
    assert_eq!(style_key("Whitewash Wattle"), "whitewash_wattle");
    assert_eq!(style_key("Cherry & Ink"), "cherry_ink");
}

#[test]
fn enums_read_as_words() {
    let spec = HouseSpec {
        roof: Some(RoofStyle::Gable(GablePitch::Stairs)),
        timber: Some(TimberPattern::Decorated { spacing: 3 }),
        cellar: Some(CellarSpec::Themed { theme: "wine".into() }),
        rooms: Some(vec![vec![RoomType::GreatRoom, RoomType::MultiBedroom]]),
        ..Default::default()
    };
    let yaml = spec.to_yaml().unwrap();
    assert!(yaml.contains("gable: stairs"), "{yaml}");
    assert!(yaml.contains("decorated:"), "{yaml}");
    assert!(yaml.contains("spacing: 3"), "{yaml}");
    assert!(yaml.contains("theme: wine"), "{yaml}");
    assert!(yaml.contains("great_room") && yaml.contains("multi_bedroom"), "{yaml}");
    assert!(!yaml.contains("seed"), "unset fields are left out: {yaml}");
    let flat = HouseSpec { roof: Some(RoofStyle::Flat), cellar: Some(CellarSpec::Built(false)), ..Default::default() };
    let yaml = flat.to_yaml().unwrap();
    assert!(yaml.contains("roof: flat") && yaml.contains("cellar: false"), "{yaml}");
    assert_eq!(HouseSpec::from_yaml(&yaml).unwrap(), flat);
}

#[test]
fn partial_specs_parse() {
    let spec = HouseSpec::from_yaml("seed: 5\n").unwrap();
    assert_eq!(spec, HouseSpec { seed: Some(5), ..Default::default() });

    let spec = HouseSpec::from_yaml("culture: japanese\nroof: { hipped: slab }\n").unwrap();
    assert_eq!(
        spec,
        HouseSpec {
            culture: Some(Culture::Japanese),
            roof: Some(RoofStyle::Hipped(HippedPitch::Slab)),
            ..Default::default()
        }
    );

    let spec = HouseSpec::from_yaml("roof: irimoya\ncellar: true\nfootprint: [{ x: 0, z: 0, w: 9, h: 7 }]\n").unwrap();
    assert_eq!(spec.roof, Some(RoofStyle::Irimoya));
    assert_eq!(spec.cellar, Some(CellarSpec::Built(true)));
    assert_eq!(spec.footprint, Some(vec![RectSpec { x: 0, z: 0, w: 9, h: 7, floors: None }]));
    assert_eq!(spec.size, None);
}

/// A built house's resolved spec survives YAML both ways, and its
/// footprint, floors and room types are the house's own.
#[tokio::test]
async fn emitted_spec_matches_the_house() {
    let data = LoadedData::load().expect("data");
    let mut checked = 0;
    for (k, (culture, size)) in [
        (Culture::Medieval, SizeClass::Manor),
        (Culture::Medieval, SizeClass::House),
        (Culture::Japanese, SizeClass::Hall),
        (Culture::Desert, SizeClass::Hall),
        (Culture::Medieval, SizeClass::Cottage),
    ]
    .into_iter()
    .enumerate()
    {
        for s in 0..2 {
            let roofs = culture.roof_styles();
            let roof = roofs[(k + s) % roofs.len()];
            let seed = HouseSeed(3000 + 10 * k as i64 + s as i64);
            let Some((house, spec)) = build_with_spec(&data, culture, size, roof, seed).await else { continue };

            let yaml = spec.to_yaml().unwrap();
            assert_eq!(HouseSpec::from_yaml(&yaml).unwrap(), spec, "round trip:\n{yaml}");

            let shift = plot_bounds().min();
            let rects: Vec<Rect2D> = spec
                .footprint
                .as_ref()
                .unwrap()
                .iter()
                .map(|r| Rect2D::new(Point2D::new(r.x, r.z) + shift, Point2D::new(r.w, r.h)))
                .collect();
            let corners = |rs: &[Rect2D]| rs.iter().map(|r| (r.min(), r.size)).collect::<Vec<_>>();
            assert_eq!(corners(&rects), corners(house.footprint.rects()), "{culture:?} {size:?}: footprint\n{yaml}");
            let floors: Vec<u32> = spec.footprint.as_ref().unwrap().iter().map(|r| r.floors.unwrap()).collect();
            assert_eq!(floors, house.frame.floor_counts().to_vec(), "{culture:?} {size:?}: floors\n{yaml}");

            let rooms = spec.rooms.as_ref().unwrap();
            assert_eq!(rooms.len(), rects.len());
            for (i, list) in rooms.iter().enumerate() {
                let attic = usize::from(house.has_attic);
                assert_eq!(list.len(), floors[i] as usize + attic, "rect {i}: one room per floor (+ attic)\n{yaml}");
                for (f, ty) in list.iter().enumerate() {
                    let room = house
                        .room_plan
                        .rooms
                        .iter()
                        .find(|r| r.rect_index == i && r.floor == f as u32)
                        .expect("room for every rect and floor");
                    assert_eq!(*ty, room.room_type, "rect {i} floor {f}\n{yaml}");
                }
            }
            assert_eq!(spec.attic, Some(house.has_attic));
            assert_eq!(matches!(spec.cellar, Some(CellarSpec::Themed { .. })), house.has_cellar);
            assert_eq!(spec.roof, Some(house.roof_style));
            assert_eq!(spec.timber, Some(house.timber_pattern));
            assert_eq!(spec.seed, Some(seed.0));
            assert!(spec.site.as_ref().unwrap().front_door.is_some(), "front door recorded");
            checked += 1;
        }
    }
    assert!(checked >= 6, "only {checked} houses fit their plots");
}

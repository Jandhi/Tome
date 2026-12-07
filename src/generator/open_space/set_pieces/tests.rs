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

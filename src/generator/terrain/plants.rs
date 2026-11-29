//! Plants that aren't trees (see [`super::tree`]), built block by block.

use crate::editor::Editor;
use crate::geometry::{Point2D, Point3D};
use crate::minecraft::string_to_block;
use crate::noise::RNG;

async fn put(editor: &Editor, x: i32, y: i32, z: i32, id: &str) {
    let block = string_to_block(id).unwrap_or_else(|| panic!("bad block id: {id}"));
    editor.place_block(&block, Point3D::new(x, y, z)).await;
}

async fn put_forced(editor: &Editor, x: i32, y: i32, z: i32, id: &str) {
    let block = string_to_block(id).unwrap_or_else(|| panic!("bad block id: {id}"));
    editor.place_block_forced(&block, Point3D::new(x, y, z)).await;
}

/// A clump of bamboo round `c`: three to five stalks on `bed` cells next to
/// it, four to seven high. Returns the stalk cells.
pub async fn bamboo_clump(editor: &Editor, c: Point2D, bed: &[Point2D], height_at: &dyn Fn(Point2D) -> Option<i32>, rng: &mut RNG) -> Vec<Point2D> {
    let mut cells: Vec<Point2D> = bed.iter().copied().filter(|b| (b.x - c.x).abs() <= 1 && (b.y - c.y).abs() <= 1).collect();
    cells.sort_by_key(|b| (b.x, b.y));
    rng.shuffle(&mut cells);
    cells.truncate(rng.rand_i32_range(3, 6) as usize);
    for &s in &cells {
        let Some(h) = height_at(s) else { continue; };
        put_forced(editor, s.x, h - 1, s.y, "minecraft:grass_block").await;
        let tall = rng.rand_i32_range(4, 8);
        for i in 0..tall {
            let leaves = match tall - 1 - i {
                0 | 1 => "large",
                2 => "small",
                _ => "none",
            };
            put(editor, s.x, h + i, s.y, &format!("minecraft:bamboo[age=1,leaves={leaves},stage=0]")).await;
        }
    }
    cells
}

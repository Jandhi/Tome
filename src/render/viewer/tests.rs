use super::*;
use crate::geometry::Point3D;

fn scene_with(blocks: &[(i32, i32, i32, &str)]) -> Scene {
    let mut s = Scene::new(Rect3D { origin: Point3D::new(0, 60, 0), size: Point3D::new(8, 8, 8) });
    for &(x, y, z, b) in blocks {
        s.insert(Point3D::new(x, y, z), b);
    }
    s
}

/// Rectangle records (flat ones, then textured A ones): the five `i16`
/// coordinates and the dir of each. Both layouts share that prefix, so
/// the geometry checks hold with or without a Minecraft jar.
fn faces(scene: &Scene) -> (Vec<[i16; 5]>, Vec<u8>, ViewerStats) {
    let g = VoxelGrid::from_scene(scene, None).unwrap();
    let e = export(&g).unwrap();
    let mut bytes = e.flat;
    let mut rotated = 0;
    if let Some(t) = &e.textured {
        bytes.extend_from_slice(&t.faces[..t.a_count * RECORD_BYTES]);
        rotated = t.r_count;
    }
    assert_eq!(bytes.len(), (e.stats.faces - rotated) * RECORD_BYTES);
    let mut recs = Vec::new();
    let mut dirs = Vec::new();
    for r in bytes.chunks(RECORD_BYTES) {
        let v = |i: usize| i16::from_le_bytes([r[i * 2], r[i * 2 + 1]]);
        recs.push([v(0), v(1), v(2), v(3), v(4)]);
        dirs.push(r[10]);
    }
    (recs, dirs, e.stats)
}

#[test]
fn lone_cube_has_six_faces() {
    let (recs, dirs, stats) = faces(&scene_with(&[(1, 61, 1, "minecraft:stone")]));
    assert_eq!(stats.faces, 6);
    assert_eq!(stats.partial_faces, 0);
    let mut d = dirs.clone();
    d.sort_unstable();
    assert_eq!(d, vec![0, 1, 2, 3, 4, 5]);
    // Every face is a full 16x16 quad anchored on the cell, which is local
    // (1, 0, 1): the grid's y range shrinks to the blocks present.
    let cell = [1, 0, 1];
    for (r, &dir) in recs.iter().zip(&dirs) {
        assert_eq!((r[3], r[4]), (16, 16));
        let axis = (dir / 2) as usize;
        let plane = if dir % 2 == 0 { (cell[axis] + 1) * 16 } else { cell[axis] * 16 };
        assert_eq!(r[axis], plane, "dir {dir}");
    }
}

#[test]
fn adjacent_cubes_merge_and_hide_shared_face() {
    // Two stone side by side along x: shared faces culled, the rest merged into 6 quads.
    let s = scene_with(&[(1, 61, 1, "minecraft:stone"), (2, 61, 1, "minecraft:stone")]);
    let (recs, dirs, stats) = faces(&s);
    assert_eq!(stats.faces, 6);
    let top = recs.iter().zip(&dirs).find(|(_, &d)| d == 2).unwrap().0;
    assert_eq!(top, &[16, 16, 16, 32, 16]);
    // Different colours (or textures) do not merge.
    let s = scene_with(&[(1, 61, 1, "minecraft:stone"), (2, 61, 1, "minecraft:oak_planks")]);
    assert_eq!(faces(&s).2.faces, 10);
}

#[test]
fn slab_on_cube_culls_the_touching_faces() {
    let s = scene_with(&[(1, 61, 1, "minecraft:stone"), (1, 62, 1, "minecraft:stone_slab[type=bottom]")]);
    let (recs, dirs, stats) = faces(&s);
    // Cube: 6 (its top stays, the slab is not a full block). Slab: 5 (bottom hidden by the cube).
    assert_eq!(stats.merged_faces, 6);
    assert_eq!(stats.partial_faces, 5);
    // Slab cell is local y = 1, so its top sits at 16 + 8 sixteenths.
    let slab_top = recs.iter().zip(&dirs).filter(|(_, &d)| d == 2).find(|(r, _)| r[1] == 24).unwrap().0;
    assert_eq!(slab_top, &[16, 24, 16, 16, 16]);
}

#[test]
fn water_has_no_inner_faces() {
    let s = scene_with(&[(1, 61, 1, "minecraft:water"), (2, 61, 1, "minecraft:water"), (1, 60, 1, "minecraft:water")]);
    let (recs, _, stats) = faces(&s);
    // An L of three water cells: 3 * 6 = 18 faces minus 2 shared pairs = 14, merged where coplanar.
    assert!(stats.faces < 14, "{}", stats.faces);
    assert!(recs.iter().all(|r| r[3] > 0 && r[4] > 0));
}

#[test]
fn base64_matches_rfc_vectors() {
    assert_eq!(base64(b""), "");
    assert_eq!(base64(b"f"), "Zg==");
    assert_eq!(base64(b"fo"), "Zm8=");
    assert_eq!(base64(b"foo"), "Zm9v");
    assert_eq!(base64(b"foob"), "Zm9vYg==");
    assert_eq!(base64(b"foobar"), "Zm9vYmFy");
}

#[test]
fn writes_a_self_contained_page() {
    let s = scene_with(&[(1, 61, 1, "minecraft:stone"), (2, 61, 1, "minecraft:glass")]);
    let dir = std::env::temp_dir().join("tome_viewer_test");
    let path = dir.join("viewer.html");
    let stats = write_viewer_html(&s, None, &path).unwrap();
    let html = std::fs::read_to_string(&path).unwrap();
    assert_eq!(stats.html_bytes, html.len());
    assert!(html.contains("cdnjs.cloudflare.com/ajax/libs/three.js/"));
    assert!(html.contains(r#""origin":[0,61,0]"#));
    for placeholder in ["__DATA__", "__META__", "__TITLE__", "__TEX__", "__ATLAS__", "<!--@"] {
        assert!(!html.contains(placeholder), "{placeholder} left in the page");
    }
}

#[test]
fn template_variants_select_their_lines() {
    let flat = template(false, false);
    let textured = template(true, false);
    assert!(!flat.contains("<!--@") && !textured.contains("<!--@"));
    assert!(flat.contains("__DATA__") && textured.contains("__DATA__"));
    assert!(!flat.contains("__TEX__") && !flat.contains("__ATLAS__"));
    assert!(textured.contains("__TEX__") && textured.contains("__ATLAS__"));
    // Markers come in balanced if/[else/]end groups, and the line endings
    // of the file survive the split.
    let count = |m: &str| HTML_TEMPLATE.lines().filter(|l| l.trim() == m).count();
    assert_eq!(count("<!--@if textured-->") + count("<!--@if lit-->"), count("<!--@end-->"));
    assert!(count("<!--@else-->") <= count("<!--@if textured-->") + count("<!--@if lit-->"));
    assert_eq!(flat.contains('\r'), HTML_TEMPLATE.contains('\r'));
    assert!(flat.len() < textured.len());
    // Lit pages carry the light buffer and nothing else lit-only leaks into unlit ones.
    for (unlit, lit) in [(&flat, template(false, true)), (&textured, template(true, true))] {
        assert!(!unlit.contains("__LIGHT__") && lit.contains("__LIGHT__"));
        assert!(!lit.contains("<!--@"));
        assert!(unlit.len() < lit.len());
    }
}

#[test]
fn rotated_quads_keep_their_winding_and_dir() {
    // A full-cube Up face in the element frame, no local rotation.
    let tex = Arc::new(Texture { size: 16, rgba: vec![[0, 0, 0, 255]; 256], avg: [0, 0, 0, 255] });
    let ft = FaceTex {
        texture: tex,
        origin: [0.0, 16.0, 0.0],
        du: [16.0, 0.0, 0.0],
        dv: [0.0, 0.0, 16.0],
        uv: [0.0, 0.0, 16.0, 16.0],
        tint: None,
        shade: true,
    };
    let e = Element { from: [0.0; 3], to: [16.0; 3], faces: vec![(Face6::Up, ft)], local: None };
    let (_, ft) = &e.faces[0];
    let q = rotated_quad(&e, ft, 2, 0, false, 0.0);
    let c = q.corners;
    // Counter-clockwise seen from above: (c1 - c0) x (c2 - c1) points up.
    let (a, b) = (sub(c[1], c[0]), sub(c[2], c[1]));
    let cross_y = a[2] * b[0] - a[0] * b[2];
    assert!(cross_y > 0.0, "corners {c:?}");
    assert_eq!(c[0], [0.0, 1.0, 0.0]);
    assert_eq!(c[2], [1.0, 1.0, 1.0]);
    assert_eq!(q.dir, 2);
    assert_eq!(dominant_dir([0.1, -0.9, 0.2]), 3);
    assert_eq!(dominant_dir([-0.7, 0.0, 0.69]), 1);
}

#[test]
fn orientation_reads_minecraft_face_frames() {
    let tex = Arc::new(Texture { size: 16, rgba: vec![[0, 0, 0, 255]; 256], avg: [0, 0, 0, 255] });
    let ft = |origin: V3, du: V3, dv: V3| FaceTex {
        texture: tex.clone(),
        origin,
        du,
        dv,
        uv: [0.0, 0.0, 16.0, 16.0],
        tint: None,
        shade: true,
    };
    let full = [0, 0, 16, 16];
    // Up: u along +x, v along +z.
    assert_eq!(orientation(&ft([0.0, 16.0, 0.0], [16.0, 0.0, 0.0], [0.0, 0.0, 16.0]), 1, full), Some((0, [16, 16])));
    // North: u along -x, v along -y (both flipped).
    assert_eq!(orientation(&ft([16.0, 16.0, 0.0], [-16.0, 0.0, 0.0], [0.0, -16.0, 0.0]), 2, full), Some((6, [16, 16])));
    // Up rotated 90 degrees: u along +z (the in-plane v axis), v along -x.
    assert_eq!(orientation(&ft([16.0, 16.0, 0.0], [0.0, 0.0, 16.0], [-16.0, 0.0, 0.0]), 1, full), Some((5, [16, 16])));
    // A frame anchored off the face's corner is not expressible.
    assert_eq!(orientation(&ft([4.0, 16.0, 0.0], [16.0, 0.0, 0.0], [0.0, 0.0, 16.0]), 1, full), None);
    // Half-height south side: the period follows the face extent.
    assert_eq!(orientation(&ft([0.0, 8.0, 16.0], [16.0, 0.0, 0.0], [0.0, -8.0, 0.0]), 2, [0, 0, 16, 8]), Some((4, [16, 8])));
}

#[test]
fn overlays_bake_over_their_base() {
    let base = Arc::new(Texture { size: 1, rgba: vec![[100, 100, 100, 255]], avg: [100, 100, 100, 255] });
    let overlay = Arc::new(Texture { size: 1, rgba: vec![[200, 200, 200, 128]], avg: [200, 200, 200, 128] });
    let mut atlas = Atlas::default();
    let (b, o) = (atlas.intern(&base), atlas.intern(&overlay));
    assert_eq!(atlas.intern(&base), b, "same Arc interns once");
    let c = atlas.composite(b, None, o, Some([0, 255, 0, 255]));
    assert_eq!(atlas.composite(b, None, o, Some([0, 255, 0, 255])), c, "baked once per combination");
    let px = atlas.textures[c as usize].rgba[0];
    // Green-tinted half-opaque overlay over grey: red/blue halve, green rises.
    assert_eq!(px[3], 255);
    assert!(px[0] < 60 && px[2] < 60 && px[1] > 140, "{px:?}");
    let (pos, w, h) = atlas.pack();
    assert_eq!(pos.len(), 3);
    assert!(w >= 16 && h >= 1);
    assert!(atlas.png(&pos, w, h).unwrap().starts_with(&[0x89, b'P', b'N', b'G']));
}

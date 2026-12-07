//! `--ramps [out_dir]`: check material chains against the real block textures.
//!
//! Every weathering ramp (a material's `more_worn` chain) and every shade chain
//! (`darker` -> `lighter`) is drawn as a strip of texture swatches into
//! `ramps.png`, and each step's side texture is measured in OKLab: mean
//! lightness `L`, chroma `C`, hue `h`, and texel spread (how busy the texture
//! is). A gradient needs neighbouring steps close in value, so steps that jump
//! too far (dE > 0.10), too little to see (dE < 0.03), change hue, or reverse
//! direction are flagged. The table goes to stdout and `ramps.txt`, with every
//! material ranked by lightness below it.
//!
//! `--blocks a,b,c;d,e` checks candidate chains of raw block ids the same way
//! (in the order given, each `;` group a chain, drawn as extra rows), for
//! trying ramps before writing their material files.

use std::fmt::Write as _;
use std::path::PathBuf;

use resvg::tiny_skia::Pixmap;

use crate::data::Loadable;
use crate::generator::materials::{Material, MaterialFeature, MaterialId};
use crate::minecraft::BlockForm;
use crate::noise::RNG;
use crate::render::assets::{assets, Assets, Rgba};
use crate::util::HashMap;

/// Largest OKLab distance between two steps that still blends.
const MAX_STEP_DE: f32 = 0.10;
/// Smallest OKLab distance that still reads as a step at house scale: below
/// it the step is too faint to see, whatever its texture does.
const MIN_STEP_DE: f32 = 0.03;
/// Hue change (degrees) that reads as a colour change rather than a shade,
/// counted only when both steps have visible colour.
const MAX_HUE_DEG: f32 = 35.0;
const MIN_CHROMA_FOR_HUE: f32 = 0.03;

const SWATCH: u32 = 64;
const GAP: u32 = 8;

/// OKLab measurements of one block's side faces.
#[derive(Clone, Copy)]
struct Measure {
    l: f32,
    a: f32,
    b: f32,
    /// Standard deviation of texel lightness: texture busyness.
    spread: f32,
}

impl Measure {
    fn chroma(&self) -> f32 {
        (self.a * self.a + self.b * self.b).sqrt()
    }
    fn hue_deg(&self) -> f32 {
        self.b.atan2(self.a).to_degrees().rem_euclid(360.0)
    }
    fn distance(&self, o: &Measure) -> f32 {
        ((self.l - o.l).powi(2) + (self.a - o.a).powi(2) + (self.b - o.b).powi(2)).sqrt()
    }
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn oklab(c: Rgba) -> [f32; 3] {
    let (r, g, b) = (srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

/// The texels of a block's side faces (top faces when it has no sides), and
/// the first such texture for the swatch.
fn side_texels(assets: &Assets, block: &str) -> Option<(Vec<Rgba>, Vec<Rgba>, u32)> {
    let geo = assets.geometry(block)?;
    let mut texels = Vec::new();
    let mut first: Option<(Vec<Rgba>, u32)> = None;
    for pass_sides in [true, false] {
        for e in &geo.elements {
            for (face, ft) in &e.faces {
                if face.is_vertical() == pass_sides {
                    continue;
                }
                let t = &ft.texture;
                let tinted: Vec<Rgba> = t
                    .rgba
                    .iter()
                    .map(|c| match ft.tint {
                        Some(tint) => [
                            (c[0] as u32 * tint[0] as u32 / 255) as u8,
                            (c[1] as u32 * tint[1] as u32 / 255) as u8,
                            (c[2] as u32 * tint[2] as u32 / 255) as u8,
                            c[3],
                        ],
                        None => *c,
                    })
                    .collect();
                texels.extend(tinted.iter().copied().filter(|c| c[3] > 0));
                first.get_or_insert((tinted, t.size));
            }
        }
        if !texels.is_empty() {
            break;
        }
    }
    let (swatch, size) = first?;
    Some((texels, swatch, size))
}

fn measure(texels: &[Rgba]) -> Measure {
    let labs: Vec<[f32; 3]> = texels.iter().map(|c| oklab(*c)).collect();
    let n = labs.len().max(1) as f32;
    let mean = |k: usize| labs.iter().map(|p| p[k]).sum::<f32>() / n;
    let (l, a, b) = (mean(0), mean(1), mean(2));
    let spread = (labs.iter().map(|p| (p[0] - l).powi(2)).sum::<f32>() / n).sqrt();
    Measure { l, a, b, spread }
}

struct Step {
    id: MaterialId,
    block: String,
    measure: Option<Measure>,
    swatch: Option<(Vec<Rgba>, u32)>,
}

/// Chains to check: every `more_worn` ramp from its clean root, then every
/// shade chain from its darkest member.
fn chains(materials: &HashMap<MaterialId, Material>) -> Vec<(&'static str, Vec<MaterialId>)> {
    let mut ids: Vec<&MaterialId> = materials.keys().collect();
    ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    let mut out = Vec::new();
    for (label, feature) in [("wear", MaterialFeature::Wear), ("shade", MaterialFeature::Shade)] {
        // A chain starts at a material nothing links to along `more`; reverse
        // links are optional, so `less` can't tell (ramps merge).
        let targets: Vec<&MaterialId> = ids.iter().filter_map(|id| materials[*id].more(feature)).collect();
        for id in &ids {
            let m = &materials[*id];
            if m.more(feature).is_none() || targets.contains(id) {
                continue;
            }
            let mut chain = vec![(*id).clone()];
            let mut current = *id;
            while let Some(next) = materials.get(current).and_then(|m| m.more(feature)) {
                if chain.contains(next) || !materials.contains_key(next) {
                    break;
                }
                chain.push(next.clone());
                current = next;
            }
            out.push((label, chain));
        }
    }
    out
}

fn block_of(material: &Material) -> Option<String> {
    let mut rng = RNG::new(0);
    material.get_block(&BlockForm::Block, &mut rng).map(|b| b.as_str().to_string())
}

fn step(assets: &Assets, materials: &HashMap<MaterialId, Material>, id: &MaterialId) -> Step {
    let block = materials.get(id).and_then(block_of).unwrap_or_else(|| "?".to_string());
    let found = side_texels(assets, &block);
    Step {
        id: id.clone(),
        measure: found.as_ref().map(|(t, _, _)| measure(t)),
        swatch: found.map(|(_, s, size)| (s, size)),
        block,
    }
}

fn flags(prev: Option<&Measure>, cur: &Measure, prev_dl: Option<f32>) -> Vec<String> {
    let mut f = Vec::new();
    let Some(p) = prev else { return f };
    let de = p.distance(cur);
    if de > MAX_STEP_DE {
        f.push(format!("BIG STEP (dE {de:.3})"));
    }
    if de < MIN_STEP_DE {
        f.push(format!("TINY STEP (dE {de:.3})"));
    }
    if p.chroma() > MIN_CHROMA_FOR_HUE && cur.chroma() > MIN_CHROMA_FOR_HUE {
        let dh = (p.hue_deg() - cur.hue_deg()).abs();
        let dh = dh.min(360.0 - dh);
        if dh > MAX_HUE_DEG {
            f.push(format!("HUE JUMP ({dh:.0} deg)"));
        }
    }
    let dl = cur.l - p.l;
    if let Some(pdl) = prev_dl {
        if pdl.abs() > 0.01 && dl.abs() > 0.01 && pdl.signum() != dl.signum() {
            f.push("REVERSES".to_string());
        }
    }
    f
}

fn draw_swatch(pm: &mut Pixmap, x0: u32, y0: u32, texels: &[Rgba], size: u32) {
    let width = pm.width();
    let data = pm.data_mut();
    for y in 0..SWATCH {
        for x in 0..SWATCH {
            // Tile the texture 4x so its pattern shows, like a patch of wall.
            let tx = (x * size * 4 / SWATCH) % size;
            let ty = (y * size * 4 / SWATCH) % size;
            let c = texels[(ty * size + tx) as usize];
            let a = c[3] as u32;
            let bg = 40u32;
            let i = (((y0 + y) * width + x0 + x) * 4) as usize;
            for k in 0..3 {
                data[i + k] = ((c[k] as u32 * a + bg * (255 - a)) / 255) as u8;
            }
            data[i + 3] = 255;
        }
    }
}

/// `extra_blocks`: a comma list of raw block ids (`--blocks a,b,c`) measured
/// and ranked too, for trying candidates before writing their material files.
pub fn run_ramps(out_dir: Option<&str>, extra_blocks: Option<&str>) -> anyhow::Result<()> {
    let out_dir = PathBuf::from(out_dir.unwrap_or("output/ramps"));
    std::fs::create_dir_all(&out_dir)?;
    let materials = Material::load()?;
    let assets = assets().ok_or_else(|| anyhow::anyhow!("no Minecraft client jar found (set TOME_MC_JAR)"))?;

    let chains = chains(&materials);
    let mut report = String::new();
    let mut flagged = 0usize;
    let mut rows: Vec<Vec<Step>> = Vec::new();

    for (label, chain) in &chains {
        let steps: Vec<Step> = chain.iter().map(|id| step(assets, &materials, id)).collect();
        writeln!(report, "\n[{label}] {}", chain.iter().map(|c| c.as_str()).collect::<Vec<_>>().join(" -> "))?;
        let mut prev: Option<Measure> = None;
        let mut prev_dl: Option<f32> = None;
        for s in &steps {
            match s.measure {
                Some(m) => {
                    let f = flags(prev.as_ref(), &m, prev_dl);
                    flagged += f.len();
                    let de = prev.map_or(String::from("     "), |p| format!("{:.3}", p.distance(&m)));
                    writeln!(
                        report,
                        "  {:<34} L {:.3}  C {:.3}  h {:>3.0}  spread {:.3}  dE {}  {}",
                        s.id.as_str(), m.l, m.chroma(), m.hue_deg(), m.spread, de, f.join(", ")
                    )?;
                    prev_dl = prev.map(|p| m.l - p.l);
                    prev = Some(m);
                }
                None => {
                    flagged += 1;
                    writeln!(report, "  {:<34} NO MODEL for {}", s.id.as_str(), s.block)?;
                }
            }
        }
        rows.push(steps);
    }

    // Every material ranked by lightness: the shortlist for new chains.
    writeln!(report, "\n[all materials by lightness]")?;
    let mut ids: Vec<&MaterialId> = materials.keys().collect();
    ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    let mut ranked: Vec<(MaterialId, String, Measure)> = ids
        .iter()
        .filter_map(|id| {
            let s = step(assets, &materials, id);
            s.measure.map(|m| (s.id, s.block, m))
        })
        .collect();
    ranked.sort_by(|a, b| b.2.l.total_cmp(&a.2.l));
    for (id, block, m) in &ranked {
        writeln!(report, "  {:<34} L {:.3}  C {:.3}  h {:>3.0}  spread {:.3}  {}", id.as_str(), m.l, m.chroma(), m.hue_deg(), m.spread, block)?;
    }

    if let Some(list) = extra_blocks {
        for group in list.split(';').map(str::trim).filter(|g| !g.is_empty()) {
            let blocks: Vec<String> = group
                .split(',')
                .map(str::trim)
                .filter(|b| !b.is_empty())
                .map(|b| if b.contains(':') { b.to_string() } else { format!("minecraft:{b}") })
                .collect();
            writeln!(report, "
[--blocks] {}", blocks.join(" -> "))?;
            let mut steps = Vec::new();
            let (mut prev, mut prev_dl): (Option<Measure>, Option<f32>) = (None, None);
            for block in blocks {
                let found = side_texels(assets, &block);
                match found.as_ref().map(|(t, _, _)| measure(t)) {
                    Some(m) => {
                        let f = flags(prev.as_ref(), &m, prev_dl);
                        flagged += f.len();
                        let de = prev.map_or(String::from("     "), |p| format!("{:.3}", p.distance(&m)));
                        writeln!(
                            report,
                            "  {:<44} L {:.3}  C {:.3}  h {:>3.0}  spread {:.3}  dE {}  {}",
                            block, m.l, m.chroma(), m.hue_deg(), m.spread, de, f.join(", ")
                        )?;
                        prev_dl = prev.map(|p| m.l - p.l);
                        prev = Some(m);
                    }
                    None => writeln!(report, "  {:<44} NO MODEL", block)?,
                }
                steps.push(Step {
                    id: MaterialId::new(block.clone()),
                    measure: found.as_ref().map(|(t, _, _)| measure(t)),
                    swatch: found.map(|(_, s, size)| (s, size)),
                    block,
                });
            }
            rows.push(steps);
        }
    }

    let cols = rows.iter().map(Vec::len).max().unwrap_or(1) as u32;
    let mut pm = Pixmap::new(GAP + cols * (SWATCH + GAP), GAP + rows.len().max(1) as u32 * (SWATCH + GAP))
        .ok_or_else(|| anyhow::anyhow!("empty ramp sheet"))?;
    pm.fill(resvg::tiny_skia::Color::from_rgba8(24, 24, 24, 255));
    for (r, steps) in rows.iter().enumerate() {
        for (c, s) in steps.iter().enumerate() {
            if let Some((texels, size)) = &s.swatch {
                draw_swatch(&mut pm, GAP + c as u32 * (SWATCH + GAP), GAP + r as u32 * (SWATCH + GAP), texels, *size);
            }
        }
    }
    pm.save_png(out_dir.join("ramps.png"))?;
    std::fs::write(out_dir.join("ramps.txt"), &report)?;

    print!("{report}");
    println!(
        "\n{} chains, {flagged} flags. Rows of {} are drawn in this order.",
        chains.len(),
        out_dir.join("ramps.png").display()
    );
    Ok(())
}

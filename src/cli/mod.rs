//! Command-line modes behind `main`'s flags: live and offline generation, scene
//! rendering, the HTML viewer, scene diffs and the house and ship showcases.

pub mod compare;
pub mod houses;
pub mod live;
pub mod offline;
pub mod ramps;
pub mod render;
pub mod ships;
pub mod view;

use crate::editor::Editor;
use crate::generator::buildings_v2::spec::HouseSpec;
use crate::generator::report::SettlementReport;
use crate::outputs::{Artifact, Outputs};

/// A fresh seed for an interactive run, taken from the wall clock. Generation is
/// fully deterministic in the seed, so the printed value reproduces the exact
/// settlement (pass it to `generate_settlement` to rebuild it).
pub fn random_seed() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(12345)
}

/// Pixels per block in settlement close-ups (as `--houses` defaults to).
const CLOSEUP_PX: u32 = 16;

/// House specs a settlement run builds, `(file name, spec)`.
pub type SettlementSpecs = Vec<(String, HouseSpec)>;

/// `--weathering none|light|heavy` for a settlement run (heavy, the default,
/// when absent).
pub fn settlement_weathering() -> anyhow::Result<crate::generator::buildings_v2::walls::Weathering> {
    let args: Vec<String> = std::env::args().collect();
    match args.iter().position(|a| a == "--weathering").and_then(|i| args.get(i + 1)) {
        None => Ok(Default::default()),
        Some(w) => serde_yaml::from_str(w).map_err(|_| anyhow::anyhow!("unknown --weathering {w} (none|light|heavy)")),
    }
}

/// `--window-details plain|shutters|...|mix`: what every house gets outside
/// its windows, unless its spec pins it (`None`, each culture's own, when
/// absent).
pub fn window_details() -> anyhow::Result<Option<crate::generator::buildings_v2::walls::WindowDetails>> {
    let args: Vec<String> = std::env::args().collect();
    let Some(i) = args.iter().position(|a| a == "--window-details") else { return Ok(None) };
    let kind = args.get(i + 1).map(String::as_str).unwrap_or_default();
    serde_yaml::from_str(kind)
        .map(Some)
        .map_err(|_| anyhow::anyhow!("unknown --window-details {kind:?} (plain|shutters|sills|flower_boxes|hoods|mix)"))
}

/// `--vibes a,b,...` for a settlement run: the districts' vibes in district
/// order (cycled), in place of the rolled ones (`None` when absent). Every name
/// must be a vibe in `data/district_vibes.yaml`.
pub fn settlement_vibes() -> anyhow::Result<Option<Vec<String>>> {
    let args: Vec<String> = std::env::args().collect();
    let Some(list) = args.iter().position(|a| a == "--vibes").and_then(|i| args.get(i + 1)) else { return Ok(None) };
    let data = crate::generator::districts::VibeData::load()?;
    let names: Vec<String> = list.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    for n in &names {
        if !data.vibes.contains_key(n) {
            let known: Vec<&str> = data.vibes.keys().map(String::as_str).collect();
            anyhow::bail!("unknown vibe {n:?} in --vibes (one of {})", known.join(", "));
        }
    }
    anyhow::ensure!(!names.is_empty(), "--vibes needs at least one vibe");
    Ok(Some(names))
}

/// `--culture medieval|desert|japanese` for a settlement run, in place of the
/// one drawn from the build area's climate (`None` when absent).
pub fn settlement_culture() -> anyhow::Result<Option<crate::generator::buildings_v2::Culture>> {
    use crate::generator::buildings_v2::Culture;
    let args: Vec<String> = std::env::args().collect();
    Ok(match args.iter().position(|a| a == "--culture").and_then(|i| args.get(i + 1)).map(String::as_str) {
        None => None,
        Some("medieval") => Some(Culture::Medieval),
        Some("desert") => Some(Culture::Desert),
        Some("japanese") => Some(Culture::Japanese),
        Some(other) => anyhow::bail!("unknown --culture {other} (medieval|desert|japanese)"),
    })
}

/// Every `--spec <file>` of a settlement run (repeatable), read and parsed up
/// front so a typo fails before anything is generated. The settlement checks
/// the rest once it knows its culture, and seats each on the first road slot
/// it fits.
pub fn settlement_specs(args: &[String]) -> anyhow::Result<SettlementSpecs> {
    args.windows(2)
        .filter(|w| w[0] == "--spec")
        .map(|w| {
            let path = std::path::Path::new(&w[1]);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| w[1].clone());
            Ok((name, HouseSpec::load(path)?))
        })
        .collect()
}

/// Write the run's artifacts that `out` asks for into `dir`: `metrics.json`
/// (the [`SettlementReport`]), every house's spec
/// (`houses/house_<n>.spec.yaml`), the captured `settlement.scene`, its
/// rendered views and `viewer.html`. The scene is only captured when something
/// needs it.
pub fn save_and_render_settlement(
    editor: &Editor,
    seed: i64,
    source: &str,
    dir: &std::path::Path,
    report: &mut SettlementReport,
    out: Outputs,
) -> anyhow::Result<()> {
    let captured_at = chrono::Local::now().to_rfc3339();
    report.source = source.into();
    report.captured_at = captured_at.clone();
    std::fs::create_dir_all(dir)?;
    if out.has(Artifact::Metrics) {
        let metrics_path = dir.join("metrics.json");
        report.save(&metrics_path)?;
        println!("Saved metrics to {}", metrics_path.display());
    }
    if out.has(Artifact::Specs) {
        // One spec per buildings_v2 house; the directory is rewritten whole so a
        // rerun with fewer houses leaves no stale specs behind.
        let houses_dir = dir.join("houses");
        if houses_dir.exists() {
            std::fs::remove_dir_all(&houses_dir)?;
        }
        std::fs::create_dir_all(&houses_dir)?;
        for (n, spec) in report.house_specs.iter().enumerate() {
            spec.save(houses_dir.join(format!("house_{n:03}.spec.yaml")))?;
        }
        println!("Saved {} house specs to {}", report.house_specs.len(), houses_dir.display());
    }
    if [Artifact::Scene, Artifact::Renders, Artifact::Viewer, Artifact::Closeups].iter().any(|a| out.has(*a)) {
        let mut scene = editor.capture_scene();
        let b = scene.bounds;
        scene.meta.insert("seed".into(), seed.to_string());
        scene.meta.insert("source".into(), source.into());
        scene.meta.insert("captured_at".into(), captured_at);
        scene.meta.insert(
            "build_area".into(),
            format!("origin {} {} {} size {} {} {}", b.origin.x, b.origin.y, b.origin.z, b.size.x, b.size.y, b.size.z),
        );
        if out.has(Artifact::Scene) {
            let scene_path = dir.join("settlement.scene");
            scene.save(&scene_path)?;
            println!("Saved scene ({} blocks) to {}", scene.blocks.len(), scene_path.display());
        }
        if out.has(Artifact::Renders) {
            for path in crate::render::render_all(&scene, dir)? {
                println!("Rendered {}", path.display());
            }
        }
        if out.has(Artifact::Viewer) {
            view::write_viewer(&scene, &dir.join("viewer.html"))?;
        }
        if out.has(Artifact::Closeups) {
            let t = std::time::Instant::now();
            let closeups_dir = dir.join("closeups");
            let n = crate::generator::buildings_v2::showcase::render_settlement_closeups(
                &scene,
                &report.closeup_houses,
                &editor.owners(),
                editor.world().build_area.origin,
                &closeups_dir,
                CLOSEUP_PX,
            )?;
            println!("Rendered close-ups of {n} houses into {} in {:.1?}", closeups_dir.display(), t.elapsed());
        }
    }
    println!("Run output in {} ({})", dir.display(), out.names());
    Ok(())
}

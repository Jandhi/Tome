//! `--houses` and `--furniture`: render individual buildings and furniture pieces.

use crate::generator::buildings_v2::furnish::{data::FurnitureData, preview::render_previews};
use crate::generator::buildings_v2::{
    footprint::SizeClass,
    showcase::{parse_rects, run_showcase, ShowcaseOptions, SizeSpec},
    Culture,
};
use crate::outputs::Outputs;
use crate::render::light::Lighting;

/// `--houses [--culture c] [--seed n] [--count n] [--size s] [--rects "x,z,w,h;..."] [--jetty] [--knee-wall] [--tall-top]
/// [--variants] [--condition new|aged|decrepit|ruin|burnt] [--live] [--px n] [--light day|night|dusk|<0..1>] [--spec file.yaml ...]`: build individual houses and render each one,
/// under `output/houses/[live-]<culture>-<seed>[...]/`. `--spec` (repeatable) builds
/// house specs instead, under `output/houses/spec-<stem>[+n][-x<count>]/`: one house per
/// spec, or `--count N` of each (a sweep: only the spec's open fields vary). The flags fill
/// a spec's open fields (`--culture`, `--size`, `--jetty`, `--knee-wall`, `--tall-top`, `--rects`). Offline on a blank flat
/// world by default; `--live` builds into the server's build area. `--variants`
/// builds one row per upper-storey variant (base, knee, tall, both). `--light`
/// lights the room views with sky light and lamps (the directory gains `-day`, `-night`, ...).
pub async fn run_houses(args: &[String], out: Outputs) -> anyhow::Result<()> {
    let arg_after = |flag: &str, n: usize| {
        args.iter().position(|a| a == flag).and_then(|i| args.get(i + n)).map(String::as_str)
    };
    let culture = match arg_after("--culture", 1).unwrap_or("medieval") {
        "medieval" => Culture::Medieval,
        "desert" => Culture::Desert,
        "japanese" => Culture::Japanese,
        other => anyhow::bail!("unknown --culture {other} (medieval|desert|japanese)"),
    };
    let size = match arg_after("--size", 1).unwrap_or("mixed") {
        "mixed" => SizeSpec::Mixed,
        "cottage" => SizeSpec::One(SizeClass::Cottage),
        "house" => SizeSpec::One(SizeClass::House),
        "hall" => SizeSpec::One(SizeClass::Hall),
        "manor" => SizeSpec::One(SizeClass::Manor),
        other => anyhow::bail!("unknown --size {other} (cottage|house|hall|manor|mixed)"),
    };
    // Every `--spec <file>` (repeatable).
    let specs: Vec<std::path::PathBuf> = args
        .windows(2)
        .filter(|w| w[0] == "--spec")
        .map(|w| std::path::PathBuf::from(&w[1]))
        .collect();
    let opts = ShowcaseOptions {
        culture,
        seed: arg_after("--seed", 1).map(str::parse).transpose()?.unwrap_or(42),
        // One house per spec unless --count asks for a sweep.
        count: arg_after("--count", 1).map(str::parse).transpose()?.unwrap_or(if specs.is_empty() { 6 } else { 1 }),
        size,
        jetty: args.iter().any(|a| a == "--jetty"),
        knee_wall: args.iter().any(|a| a == "--knee-wall"),
        tall_top: args.iter().any(|a| a == "--tall-top"),
        weathering: arg_after("--weathering", 1)
            .map(|w| serde_yaml::from_str::<crate::generator::buildings_v2::walls::Weathering>(w)
                .map_err(|_| anyhow::anyhow!("unknown --weathering {w} (none|light|heavy)")))
            .transpose()?,
        condition: arg_after("--condition", 1)
            .map(|c| serde_yaml::from_str::<crate::generator::buildings_v2::condition::Condition>(c)
                .map_err(|_| anyhow::anyhow!("unknown --condition {c} (new|aged|decrepit|ruin|burnt)")))
            .transpose()?,
        window_details: super::window_details()?,
        variants: args.iter().any(|a| a == "--variants"),
        live: args.iter().any(|a| a == "--live"),
        px: arg_after("--px", 1).map(str::parse).transpose()?.unwrap_or(16),
        rects: arg_after("--rects", 1).map(parse_rects).transpose()?,
        lighting: arg_after("--light", 1).map(Lighting::parse).transpose()?,
        specs,
        out,
    };
    run_showcase(&opts).await?;
    Ok(())
}

/// `--gardens [--culture c|all] [--seed n] [--count n] [--all-features] [--culture-file f.yaml] [--live [--at x,z]]`: house gardens on
/// fixed plots, one test street per density ring (core, middle, outer) per culture,
/// every garden layout in each, rendered under `output/gardens/<culture|all>-<seed>[-live]/`.
/// `--live` builds into the server's build area (offset `--at x,z` from its minimum
/// corner) and teleports the players to it. `--all-features` gives every garden
/// that can take one a rare feature; `--culture-file` gardens every street with
/// that garden style file instead of the culture's own (to try a mix out).
pub async fn run_gardens(args: &[String]) -> anyhow::Result<()> {
    let arg_after = |flag: &str, n: usize| {
        args.iter().position(|a| a == flag).and_then(|i| args.get(i + n)).map(String::as_str)
    };
    let cultures = match arg_after("--culture", 1).unwrap_or("medieval") {
        "medieval" => vec![Culture::Medieval],
        "desert" => vec![Culture::Desert],
        "japanese" => vec![Culture::Japanese],
        "all" => vec![Culture::Medieval, Culture::Japanese, Culture::Desert],
        other => anyhow::bail!("unknown --culture {other} (medieval|desert|japanese|all)"),
    };
    let seed = arg_after("--seed", 1).map(str::parse).transpose()?.unwrap_or(42);
    let count = arg_after("--count", 1).map(str::parse).transpose()?.unwrap_or(8);
    let live = args.iter().any(|a| a == "--live");
    // `--at x,z`: offset from the build area's minimum corner (live only).
    let at = match arg_after("--at", 1) {
        None => crate::geometry::Point2D::new(0, 0),
        Some(v) => {
            let n: Vec<i32> = v.split(',').filter_map(|p| p.trim().parse().ok()).collect();
            anyhow::ensure!(n.len() == 2, "--at wants x,z");
            crate::geometry::Point2D::new(n[0], n[1])
        }
    };
    let style_file = arg_after("--culture-file", 1);
    crate::generator::city_houses::garden_showcase::run_garden_showcase(
        &cultures,
        seed,
        count,
        live,
        at,
        args.iter().any(|a| a == "--all-features"),
        style_file,
    )
    .await?;
    Ok(())
}

/// `--furniture <name[,name...]> [out_dir]`: render each named piece alone in a
/// preview corner (default `output/furniture`).
pub fn run_furniture(names: &str, out_dir: Option<&str>) -> anyhow::Result<()> {
    let names: Vec<String> = names.split(',').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
    let out_dir = std::path::PathBuf::from(out_dir.unwrap_or("output/furniture"));
    for path in render_previews(&FurnitureData::load()?, &names, &out_dir)? {
        println!("Rendered {}", path.display());
    }
    Ok(())
}

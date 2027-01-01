//! `--ships`: render individual ships.

use crate::generator::buildings_v2::Culture;
use crate::generator::ships::showcase::{run_showcase, ShipSize, ShowcaseOptions};
use crate::outputs::Outputs;
use crate::render::light::Lighting;

/// `--ships [--culture medieval|desert|japanese] [--size small|medium|large|huge|mixed|<length>] [--seed n] [--count n] [--px n]
/// [--light day|night|dusk|<0..1>]`: build ships on open water and render each one close up,
/// under `output/ships/<culture>-<size>-<seed>[-<light>]/`. No server. Without `--count` there is one
/// ship per length the size covers (`mixed`: every length towns use, smallest first).
pub async fn run_ships(args: &[String], out: Outputs) -> anyhow::Result<()> {
    // A flag's value, refusing a missing one (`--size --seed 3`) instead of
    // taking the next flag for it.
    let value = |flag: &str| -> anyhow::Result<Option<&str>> {
        let Some(i) = args.iter().position(|a| a == flag) else { return Ok(None) };
        match args.get(i + 1).map(String::as_str).filter(|v| !v.starts_with("--")) {
            Some(v) => Ok(Some(v)),
            None => anyhow::bail!("{flag} needs a value"),
        }
    };
    let positive = |flag: &str| -> anyhow::Result<Option<u32>> {
        let Some(v) = value(flag)? else { return Ok(None) };
        match v.parse::<u32>() {
            Ok(n) if n > 0 => Ok(Some(n)),
            _ => anyhow::bail!("{flag} takes a positive whole number, not {v}"),
        }
    };
    let size = value("--size")?.map(ShipSize::parse).transpose()?.unwrap_or(ShipSize::Mixed);
    let seed = match value("--seed")? {
        Some(v) => v.parse().map_err(|_| anyhow::anyhow!("--seed takes a whole number, not {v}"))?,
        None => 42,
    };
    let culture = match value("--culture")?.unwrap_or("medieval") {
        "medieval" => Culture::Medieval,
        "desert" => Culture::Desert,
        "japanese" => Culture::Japanese,
        other => anyhow::bail!("unknown --culture {other} (medieval|desert|japanese)"),
    };
    let opts = ShowcaseOptions {
        culture,
        size,
        seed,
        count: positive("--count")?.map_or_else(|| size.lengths().len(), |n| n as usize),
        px: positive("--px")?.unwrap_or(16),
        lighting: value("--light")?.map(Lighting::parse).transpose()?,
        out,
    };
    run_showcase(&opts).await?;
    Ok(())
}

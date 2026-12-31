//! `--ships`: render individual ships.

use crate::generator::buildings_v2::Culture;
use crate::generator::ships::showcase::{run_showcase, ShipSize, ShowcaseOptions};
use crate::generator::ships::{DeckAddition, Figurehead, Fitting, Fittings, RiggingMaterial, Structures};
use crate::outputs::Outputs;
use crate::render::light::Lighting;

/// `--ships [--culture medieval|desert|japanese] [--size small|medium|large|huge|mixed|<length>] [--seed n] [--count n] [--px n]
/// [--structures all|none|[long-][tall-]gallery,[long-]forecastle,deckhouse] [--fittings all|none|<name,...>] [--rigging fence|fence-chain|bars-chain]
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
    let structures = match value("--structures")? {
        None => Structures::default(),
        Some("none") => Structures::only(&[]),
        Some("all") => Structures::only(&DeckAddition::STRUCTURES.map(|(_, kind)| kind)),
        Some(list) => {
            // `long-` and `tall-` in front of a name ask for that version of it.
            let (mut kinds, mut long, mut tall) = (Vec::new(), Vec::new(), false);
            for item in list.split(',') {
                let mut name = item;
                let (mut is_long, mut is_tall) = (false, false);
                loop {
                    if let Some(rest) = name.strip_prefix("long-") {
                        (name, is_long) = (rest, true);
                    } else if let Some(rest) = name.strip_prefix("tall-") {
                        (name, is_tall) = (rest, true);
                    } else {
                        break;
                    }
                }
                let kind = DeckAddition::STRUCTURES.iter().find(|(n, _)| *n == name).map(|(_, kind)| *kind);
                let Some(kind) = kind.filter(|&k| {
                    (!is_long || k != DeckAddition::Cabin) && (!is_tall || k == DeckAddition::Gallery)
                }) else {
                    anyhow::bail!("unknown structure {item} (all|none, or a list of [long-][tall-]gallery,[long-]forecastle,deckhouse)");
                };
                kinds.push(kind);
                if is_long {
                    long.push(kind);
                }
                tall |= is_tall;
            }
            Structures::only(&kinds)
                .with_long(long.contains(&DeckAddition::Gallery), long.contains(&DeckAddition::Forecastle))
                .with_tall_gallery(tall)
        }
    };
    let fittings = match value("--fittings")? {
        None => Fittings::default(),
        Some("none") => Fittings::only(&[]),
        Some("all") => Fittings::only(&Fitting::ALL),
        Some(list) => {
            let (mut kinds, mut figure) = (Vec::new(), None);
            for name in list.split(',') {
                if let Some(kind) = Fitting::ALL.into_iter().find(|f| f.name() == name) {
                    kinds.push(kind);
                } else if let Some((_, f, _)) = Figurehead::ALL.into_iter().find(|(n, ..)| *n == name) {
                    kinds.push(Fitting::Figurehead);
                    figure = Some(f);
                } else {
                    let known: Vec<&str> =
                        Fitting::ALL.iter().map(|f| f.name()).chain(Figurehead::ALL.iter().map(|(n, ..)| *n)).collect();
                    anyhow::bail!("unknown fitting {name} (all|none, or a list of {})", known.join(","));
                }
            }
            let fittings = Fittings::only(&kinds);
            figure.map_or(fittings, |f| fittings.with_figurehead(f))
        }
    };
    let rigging = match value("--rigging")? {
        None => None,
        Some(name) => match RiggingMaterial::ALL.into_iter().find(|r| r.name() == name) {
            Some(rigging) => Some(rigging),
            None => anyhow::bail!("unknown rigging {name} (fence|fence-chain|bars-chain)"),
        },
    };
    let opts = ShowcaseOptions {
        culture,
        size,
        seed,
        count: positive("--count")?.map_or_else(|| size.lengths().len(), |n| n as usize),
        structures,
        fittings,
        rigging,
        px: positive("--px")?.unwrap_or(16),
        lighting: value("--light")?.map(Lighting::parse).transpose()?,
        out,
    };
    run_showcase(&opts).await?;
    Ok(())
}

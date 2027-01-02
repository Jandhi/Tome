//! `--offline`: generation from a saved terrain snapshot, no server.

use crate::editor::{terrain_snapshot::TerrainSnapshot, World};
use crate::generator::settlement::{generate_settlement_with, SettlementOptions};
use crate::noise::Seed;

use crate::outputs::{Artifact, Outputs};

use super::{random_seed, save_and_render_settlement, SettlementSpecs};

/// `--offline <snapshot> [seed]`: build a settlement from a saved terrain snapshot
/// with no server at all, then save and render it exactly like a live run, under
/// `output/runs/offline-<seed>/`, building `specs` into it and writing what
/// `out` asks for.
pub async fn run_offline(snapshot_path: &str, seed_arg: Option<&str>, specs: SettlementSpecs, out: Outputs) -> anyhow::Result<()> {
    let t0 = std::time::Instant::now();
    let world = World::from_snapshot(TerrainSnapshot::load(snapshot_path)?);
    println!("Loaded snapshot {snapshot_path} in {:.1?}", t0.elapsed());
    let seed = match seed_arg {
        Some(s) => Seed(s.parse()?),
        None => Seed(random_seed()),
    };
    let mut editor = world.get_offline_editor();
    println!("Generating settlement offline with seed {}", seed.0);
    let t1 = std::time::Instant::now();
    let options = SettlementOptions {
        house_specs: specs,
        closeups: out.has(Artifact::Closeups),
        weathering: super::settlement_weathering()?,
        window_details: super::window_details()?,
        vibes: super::settlement_vibes()?,
        ..Default::default()
    };
    let mut report = generate_settlement_with(&mut editor, seed, super::settlement_culture()?, &options).await;
    println!("Generated in {:.1?}", t1.elapsed());
    let dir = std::path::PathBuf::from("output/runs").join(format!("offline-{}", seed.0));
    let t2 = std::time::Instant::now();
    // The terrain came from a snapshot file: there is none to write.
    save_and_render_settlement(&editor, seed.0, "offline", &dir, &mut report, out.without(Artifact::Snapshot))?;
    println!("Saved and rendered in {:.1?}; total {:.1?}", t2.elapsed(), t0.elapsed());
    Ok(())
}

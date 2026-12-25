//! Offline importer for the reviewed logo packs. There is deliberately no
//! interpreter for manifest commands, options, game paths or output locations.
use super::{active, stage};
use crate::{
    mod_dependencies::{regular_file, snapshot},
    mods,
};
use anyhow::{Context, Result, ensure};
use larp_launcher::mod_plan::Download;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

pub(super) const ZIP_19: &str = "c7db05d9ad3d111928397b310de7b6101ffd0bba53e35da6434eeb014bafce2b";
pub(super) const CREDITS_19: &str = "Vrais-Logos-Voitures-1.9/CREDITS.txt";
const ZIP_17: &str = "d86df184e6d18bbd22597e15004a0dc45fa37bb9a78a99ba6da1ff7c11080402";

struct Inventory {
    credits: &'static str,
    count: usize,
    bytes: u64,
    sha256: &'static str,
}

fn spec(zip: &str, names: bool) -> Result<Inventory> {
    let (credits, count, bytes, sha256) = match (zip, names) {
        (ZIP_19, true) => (
            CREDITS_19,
            1170,
            3_373_043_719,
            "c38741987b46486be1ec7198ab14d9bd4b8a8d06fb26f98a97db9796e2861983",
        ),
        (ZIP_19, false) => (
            CREDITS_19,
            1169,
            3_373_037_876,
            "bea6954f45d4cd828aa49bbfa1025d43e6bc9f96ae30778f49ccea66eec60ccc",
        ),
        (ZIP_17, true) => (
            "Vrais-Logos-Voitures-1.7/CREDITS.txt",
            1152,
            3_309_234_393,
            "54503d1ca235d604c9b3d9f1c19108b2a777c036d34b8e5b723794fbe8db4a83",
        ),
        (ZIP_17, false) => (
            "Vrais-Logos-Voitures-1.7/CREDITS.txt",
            1151,
            3_309_228_550,
            "755ff831f7c931fc2d617889e1f9195a063a5ac34fac6c57aa242331224f8f87",
        ),
        _ => anyhow::bail!("Unknown Real Car Logos ZIP."),
    };
    Ok(Inventory {
        credits,
        count,
        bytes,
        sha256,
    })
}

pub(super) fn check_game(game: &Path) -> Result<()> {
    for name in [
        "levels.rpf",
        "data.rpf",
        "packs.rpf",
        "data/ttdb/vehicles/ttdb_vehicles.ttpf",
        "data/ttdb/vehicles/ttdb_vehicles_loose_0_1.ttpf",
        "data/ttdb/vehicles/ttdb_vehicles_loose_1_1.ttpf",
    ] {
        regular_file(&game.join(name)).with_context(|| format!("Check game file {name}."))?;
    }
    Ok(())
}

// SHA-256 of the sorted SHA256SUMS inventory from the independent VIckiMOD
// vehicle_files check. Include credits and every resource. No generated cache,
// unexpected file or nested directory is allowed into the active installation.
fn validate(
    output: &Path,
    expected: &Inventory,
    cancel: &CancellationToken,
) -> Result<BTreeMap<String, String>> {
    let mut remaining = expected.bytes;
    let mut inventory = BTreeMap::new();
    for folder in ["", "vehicle-assets/"] {
        let dir = output.join(folder);
        ensure!(mods::check_dir(&dir)?, "Missing generated vehicle data.");
        for entry in fs::read_dir(dir)? {
            active(cancel)?;
            let entry = entry?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("Invalid generated filename."))?;
            if folder.is_empty() && name == "vehicle-assets" {
                continue;
            }
            ensure!(
                name.is_ascii() && inventory.len() < expected.count,
                "Unexpected generated assets."
            );
            let file = regular_file(&entry.path())?;
            remaining = remaining
                .checked_sub(file.metadata()?.len())
                .context("Oversized vehicle data.")?;
            inventory.insert(format!("{folder}{name}"), stage::digest(file, cancel)?);
        }
    }
    ensure!(remaining == 0, "Unexpected total size for vehicle data.");
    verify_inventory(&inventory, expected)?;
    Ok(inventory)
}

// Bind a receipt to the original ZIP digest, even for retained imports.
pub(super) fn verify_receipt(
    inventory: &BTreeMap<String, String>,
    inputs: &[String],
) -> Result<()> {
    let zip = inputs.first().context("Missing Real Car Logos ZIP.")?;
    verify_inventory(inventory, &spec(zip, inputs.len() == 2)?)
}

fn verify_inventory(inventory: &BTreeMap<String, String>, expected: &Inventory) -> Result<()> {
    let mut hash = Sha256::new();
    for (path, sha) in inventory {
        hash.update(format!("{sha}  {path}\n"));
    }
    ensure!(
        inventory.len() == expected.count && format!("{:x}", hash.finalize()) == expected.sha256,
        "The generated VIckiMOD Vehicles data did not match the verified pack inventory."
    );
    Ok(())
}

fn run(
    exe: &Path,
    pin: &str,
    game: &Path,
    output: &Path,
    logos: &Path,
    names: Option<&Path>,
    cancel: &CancellationToken,
) -> Result<()> {
    let (_locked, mut command) = stage::verified_tool(exe, pin, cancel)?;
    let cwd = exe.parent().context("Missing tools folder.")?;
    command
        .arg("--offline")
        .arg(logos)
        .arg(game)
        .arg(output)
        .args(names);
    super::run_tool(
        command,
        cwd,
        "vickimod-logos",
        std::time::Duration::from_secs(30 * 60),
        cancel,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn generate(
    inputs: &[Download],
    cache: &Path,
    exe: &Path,
    pin: &str,
    game: &Path,
    output: &Path,
    cancel: &CancellationToken,
    report: &impl Fn(&'static str),
) -> Result<BTreeMap<String, String>> {
    let work = output.parent().context("Missing staging folder.")?;
    let logos = work.join("logos.zip");
    let names = work.join("VEHICLES.md");
    ensure!(
        (1..=2).contains(&inputs.len()),
        "Invalid VIckiMOD Vehicles inputs."
    );
    let expected = spec(&inputs[0].sha256, inputs.len() == 2)?;
    snapshot(cache, &inputs[0], &logos, cancel)?;
    if let Some(list) = inputs.get(1) {
        snapshot(cache, list, &names, cancel)?;
    }
    report("preparing");
    run(
        exe,
        pin,
        game,
        output,
        &logos,
        (inputs.len() == 2).then_some(names.as_path()),
        cancel,
    )?;
    active(cancel)?;
    report("validating");
    ensure!(mods::check_dir(output)?, "Missing importer output.");
    let mut zip = ZipArchive::new(regular_file(&logos)?)?;
    let mut budget = 64 * 1024;
    stage::member(
        &mut zip,
        expected.credits,
        &output.join("real-car-logos-credits.txt"),
        &mut budget,
        cancel,
    )?;
    validate(output, &expected, cancel)
}

#[test]
fn partial_or_unexpected_generated_data_is_rejected() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let assets = dir.path().join("vehicle-assets");
    fs::create_dir(&assets)?;
    fs::write(assets.join("catalog.json"), b"{}")?;
    let cancel = CancellationToken::new();
    assert!(spec("unknown", false).is_err());
    for zip in [ZIP_17, ZIP_19] {
        for names in [true, false] {
            assert!(validate(dir.path(), &spec(zip, names)?, &cancel).is_err());
        }
    }
    fs::create_dir(assets.join("stream"))?;
    assert!(validate(dir.path(), &spec(ZIP_19, false)?, &cancel).is_err());
    Ok(())
}

//! Offline importer for the fixed v1.7 recipe. There is deliberately no
//! interpreter for manifest commands, options, game paths or output locations.
use super::{active, stage};
use crate::{
    mod_dependencies::{regular_file, snapshot},
    mods,
};
use anyhow::{Context, Result, ensure};
use larp_launcher::mod_plan::Download;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Read,
    path::Path,
};
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

const CREDITS: &str = "Vrais-Logos-Voitures-1.7/CREDITS.txt";

pub(super) fn check_game(game: &Path) -> Result<()> {
    ensure!(
        mods::check_dir(game)?,
        "Choose the game folder in Settings."
    );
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
    let version = crate::first_run::inspect(game).map_err(anyhow::Error::msg)?;
    ensure!(
        version.as_deref() == Some(env!("SIX_GAME_VERSION")),
        "Cannot confirm the supported game version for Six Vehicles."
    );
    Ok(())
}

fn digest(mut file: File, cancel: &CancellationToken) -> Result<String> {
    let mut hash = Sha256::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        active(cancel)?;
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

// SHA-256 of the sorted SHA256SUMS inventory from the independent Six Mods
// vehicle_files check. Include credits and every resource. No generated cache,
// unexpected file or nested directory is allowed into the active installation.
fn validate(output: &Path, names: bool, cancel: &CancellationToken) -> Result<()> {
    let (count, bytes, expected) = if names {
        (
            1152,
            3_309_234_393_u64,
            "2332c99140748bbaeae29e054af54f3425d22b4d927431775663eb88cb917ed1",
        )
    } else {
        (
            1151,
            3_309_228_550_u64,
            "272457f63f2c1669d5bdf1e6c8b50f98d81f59b74615e190bb20c5bce1fab06b",
        )
    };
    let mut remaining = bytes;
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
                name.is_ascii() && inventory.len() < count,
                "Unexpected generated assets."
            );
            let file = regular_file(&entry.path())?;
            remaining = remaining
                .checked_sub(file.metadata()?.len())
                .context("Oversized vehicle data.")?;
            inventory.insert(format!("{folder}{name}"), digest(file, cancel)?);
        }
    }
    let mut hash = Sha256::new();
    for (path, sha) in &inventory {
        hash.update(format!("{sha}  {path}\n"));
    }
    ensure!(
        inventory.len() == count && remaining == 0 && format!("{:x}", hash.finalize()) == expected,
        "The generated Six Vehicles data did not match the verified v1.7 inventory."
    );
    Ok(())
}

#[cfg(windows)]
fn run(
    exe: &Path,
    pin: &str,
    game: &Path,
    output: &Path,
    logos: &Path,
    names: Option<&Path>,
    cancel: &CancellationToken,
) -> Result<()> {
    use std::{
        os::windows::{fs::OpenOptionsExt, process::CommandExt},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    use windows::Win32::{
        Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ},
        System::Threading::CREATE_NO_WINDOW,
    };
    // Keep the checked executable open without write/delete sharing until
    // the process exits. Never use PATH resolution, a shell or elevation.
    let locked = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(exe)?;
    ensure!(
        digest(locked.try_clone()?, cancel)? == pin,
        "The staged tool changed."
    );
    let cwd = exe.parent().context("Missing tools folder.")?;
    let mut command = Command::new(exe);
    command
        .current_dir(cwd)
        .env_clear()
        .env(
            "SystemRoot",
            std::env::var_os("SystemRoot").context("Missing SystemRoot.")?,
        )
        .env("TEMP", cwd)
        .env("TMP", cwd)
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .arg("--offline")
        .arg(logos)
        .arg(game)
        .arg(output)
        .args(names);
    active(cancel)?;
    let mut child = command.spawn().context("Could not start six-logos.exe.")?;
    let start = Instant::now();
    let result = (|| -> Result<()> {
        loop {
            active(cancel)?;
            ensure!(
                start.elapsed() < Duration::from_secs(1800),
                "Vehicle import timed out."
            );
            if let Some(status) = child.try_wait()? {
                ensure!(
                    status.success(),
                    "six-logos.exe failed ({status}). Check your original game files and available disk space."
                );
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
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
) -> Result<()> {
    let work = output.parent().context("Missing staging folder.")?;
    let logos = work.join("logos.zip");
    let names = work.join("VEHICLES.md");
    ensure!(
        (1..=2).contains(&inputs.len()),
        "Invalid Six Vehicles inputs."
    );
    snapshot(cache, &inputs[0], &logos, cancel)?;
    if let Some(list) = inputs.get(1) {
        snapshot(cache, list, &names, cancel)?;
    }
    report("preparing");
    #[cfg(windows)]
    run(
        exe,
        pin,
        game,
        output,
        &logos,
        (inputs.len() == 2).then_some(names.as_path()),
        cancel,
    )?;
    #[cfg(not(windows))]
    {
        let _ = (exe, pin, game);
        ensure!(false, "The vehicle importer requires Windows x64.");
    }
    active(cancel)?;
    report("validating");
    ensure!(mods::check_dir(output)?, "Missing importer output.");
    let mut zip = ZipArchive::new(regular_file(&logos)?)?;
    let mut budget = 64 * 1024;
    stage::member(
        &mut zip,
        CREDITS,
        &output.join("real-car-logos-credits.txt"),
        &mut budget,
        cancel,
    )?;
    validate(output, inputs.len() == 2, cancel)
}

#[test]
fn partial_or_unexpected_generated_data_is_rejected() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let assets = dir.path().join("vehicle-assets");
    fs::create_dir(&assets)?;
    fs::write(assets.join("catalog.json"), b"{}")?;
    let cancel = CancellationToken::new();
    for names in [true, false] {
        assert!(validate(dir.path(), names, &cancel).is_err());
    }
    fs::create_dir(assets.join("stream"))?;
    assert!(validate(dir.path(), false, &cancel).is_err());
    Ok(())
}

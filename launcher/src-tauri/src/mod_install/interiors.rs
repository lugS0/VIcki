pub(super) mod validate;

use super::{active, run_tool, stage};
use crate::{
    mod_dependencies::{read_selected, regular_file},
    mods,
};
use anyhow::{Context, Result, ensure};
use larp_launcher::mod_plan::Plan;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Source {
    Local,
    Generate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Catalog {
    source: Source,
    path: PathBuf,
    pub(super) sha256: String,
    placements: Option<usize>,
}

impl Catalog {
    pub(super) fn generator_digest(&self) -> Option<&str> {
        (self.source == Source::Generate).then_some(&self.sha256)
    }

    pub(super) fn read_existing(&self) -> Result<Vec<u8>> {
        ensure!(
            self.source == Source::Local,
            "Select a local catalog first."
        );
        let data = read_selected(&self.path, "json", validate::MAX_BYTES)?;
        ensure!(
            format!("{:x}", Sha256::digest(&data)) == self.sha256,
            "The interior catalog changed. Review the installation again."
        );
        Ok(data)
    }
}

pub(super) fn game_folder(config: &crate::Config) -> Result<PathBuf> {
    #[cfg(target_os = "linux")]
    let target = crate::platform::Environment::capture().selected_game(config)?;
    #[cfg(windows)]
    let target = config.paths.game_dir.clone();
    let (folder, _) =
        crate::first_run::resolve_game_path(target.clone()).map_err(anyhow::Error::msg)?;
    ensure!(
        mods::check_dir(&folder)?,
        "Choose the game folder in Settings."
    );
    for name in ["levels.rpf", "common.rpf"] {
        let input =
            regular_file(&folder.join(name)).with_context(|| format!("Check game file {name}."))?;
        ensure!(input.metadata()?.len() > 0, "Empty game archive {name}.");
    }
    ensure!(
        crate::first_run::inspect(&target)
            .map_err(anyhow::Error::msg)?
            .as_deref()
            == Some(env!("SIX_GAME_VERSION")),
        "Cannot confirm the supported game version for Six Interiors."
    );
    Ok(folder)
}

pub(super) fn preview(plan: &Plan, local: Option<&Path>) -> Result<Option<Catalog>> {
    if !plan.includes("interiors") {
        ensure!(
            local.is_none(),
            "Choose Six Interiors before selecting a catalog."
        );
        return Ok(None);
    }
    if let Some((path, sha256)) = plan.catalog_generator() {
        ensure!(
            local.is_none(),
            "Choose either generation or a local catalog."
        );
        return Ok(Some(Catalog {
            source: Source::Generate,
            path: path.into(),
            sha256: sha256.into(),
            placements: None,
        }));
    }
    let path = local.context("Choose an existing interiors_catalog.json.")?;
    let data = read_selected(path, "json", validate::MAX_BYTES)?;
    let count = validate::validate(&data)?;
    Ok(Some(Catalog {
        source: Source::Local,
        path: path.to_owned(),
        sha256: format!("{:x}", Sha256::digest(data)),
        placements: Some(count),
    }))
}

pub(super) fn generate(
    exe: &Path,
    pin: &str,
    root: &Path,
    game: &Path,
    cancel: &CancellationToken,
    report: &impl Fn(&'static str),
) -> Result<Vec<u8>> {
    // The scanner uses native threads. Canceling the process stops every
    // worker. Keep the output and its private review report in staging.
    let (_locked, mut command) = stage::verified_tool(exe, pin, cancel)?;
    let output = root.join("interiors_catalog.json");
    command
        .args(["generate", "--game-dir"])
        .arg(game)
        .args(["--jobs", "4", "--out"])
        .arg(&output);
    report("scanning");
    run_tool(
        command,
        root,
        "Six Interiors catalog generator",
        std::time::Duration::from_secs(90 * 60),
        cancel,
    )?;
    report("validating");
    active(cancel)?;
    let data = read_selected(&output, "json", validate::MAX_BYTES)?;
    validate::validate(&data)?;
    Ok(data)
}

#[test]
fn checks_archives_and_the_selected_game_build() -> Result<()> {
    use std::fs;
    let dir = tempfile::tempdir()?;
    let mut config = crate::Config::default();
    config.paths.game_dir = dir.path().to_owned();
    #[cfg(target_os = "linux")]
    {
        config.linux.game_file = dir.path().join("Custom.EXE");
        fs::write(&config.linux.game_file, b"fixture")?;
    }
    #[cfg(windows)]
    fs::write(dir.path().join(crate::config::GAME_EXE), b"fixture")?;
    let identity = dir.path().join("MicrosoftGame.Config");
    fs::write(
        &identity,
        format!(r#"<Identity Version="{}"/>"#, env!("SIX_GAME_VERSION")),
    )?;
    fs::write(dir.path().join("common.rpf"), b"fixture")?;
    assert!(game_folder(&config).is_err());
    fs::write(dir.path().join("levels.rpf"), b"fixture")?;
    assert_eq!(game_folder(&config)?, dir.path());
    fs::write(identity, r#"<Identity Version="0.0.0.0"/>"#)?;
    assert!(game_folder(&config).is_err());
    Ok(())
}

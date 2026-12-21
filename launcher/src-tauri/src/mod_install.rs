mod transaction;
mod trust;
pub(crate) use trust::{Trust, trust};

mod stage;
#[cfg(test)]
mod tests;
mod vehicles;

use crate::{
    Config, Launcher, Reply, begin_operation, instance,
    mod_dependencies::{self, Review},
    mods, reply,
};
use anyhow::{Context, Result, ensure};
use larp_launcher::mod_plan::{self, Plan};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, State, async_runtime, ipc::Channel};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Tool {
    path: String,
    sha256: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Preview {
    trust: Trust,
    runtime: PathBuf,
    game_dir: Option<PathBuf>,
    package_sha256: String,
    inputs: Vec<String>,
    paths: Vec<String>,
    tool: Option<Tool>,
}

#[derive(Serialize)]
pub(crate) struct Progress {
    batch: u64,
    stage: &'static str,
}

#[derive(Debug, Serialize)]
pub(crate) struct Summary {
    installed: usize,
    reused: usize,
}

struct Package {
    review: Review,
    plan: Plan,
}

impl Package {
    fn open(
        manifest_path: &Path,
        package_path: &Path,
        manifest: &str,
        selections: &[String],
    ) -> Result<Self> {
        let plan = mod_plan::plan(manifest, selections)?;
        let review = mod_dependencies::review(manifest_path, package_path, Some(manifest))?;
        ensure!(
            review.trust != Trust::Unverified,
            "Only an approved Six Vehicles package can be installed. Review the publisher and signature."
        );
        Ok(Self { review, plan })
    }

    fn preview(&self, config: &Config) -> Result<Preview> {
        let runtime = mods::runner(config)?;
        crate::platform::validate_runtime(&config.paths.larp_exe)?;
        let paths = self.plan.destinations();
        let mut tools = self.plan.tools();
        let tool = tools.next().map(|(path, sha256)| Tool {
            path: path.to_owned(),
            sha256: sha256.to_owned(),
        });
        ensure!(tools.next().is_none(), "Multiple tools are unsupported.");
        let game = &config.paths.game_dir;
        if !game.as_os_str().is_empty()
            && let Ok(folder) = game.canonicalize()
        {
            let root = runtime.canonicalize()?;
            ensure!(
                !root.starts_with(&folder) && !folder.starts_with(root.join("mods")),
                "Choose separate game and runtime folders."
            );
        }
        let game_dir = if tool.is_some() {
            vehicles::check_game(game)?;
            Some(game.clone())
        } else {
            None
        };

        // An extra folder has higher search priority. Do not install a shadowed
        // binary or turn on another copy of a deliberately disabled plugin.
        if let Some(extra) = mods::extra_dir(config)?
            && !same_file::is_same_file(&extra, runtime.join("mods")).unwrap_or(false)
        {
            for entry in std::fs::read_dir(extra)? {
                let name = entry?.file_name().to_string_lossy().to_ascii_lowercase();
                let name = name
                    .strip_suffix(".off")
                    .or_else(|| name.strip_suffix(".disabled"))
                    .unwrap_or(&name);
                ensure!(
                    !paths
                        .iter()
                        .any(|path| path.strip_prefix("mods/") == Some(name)),
                    "A selected plugin is already in the extra mods folder."
                );
            }
        }
        transaction::preflight(runtime, &paths)?;
        Ok(Preview {
            trust: self.review.trust,
            runtime: runtime.to_path_buf(),
            game_dir,
            package_sha256: self.review.catalog.package_digest().to_owned(),
            inputs: self
                .plan
                .downloads
                .iter()
                .map(|input| input.sha256.clone())
                .collect(),
            paths,
            tool,
        })
    }
}

struct Approval {
    preview: Preview,
    native: bool,
    tool: Option<String>,
}

impl Approval {
    fn check(&self, current: &Preview) -> Result<()> {
        ensure!(
            &self.preview == current,
            "The package, selection or installation folders changed. Review the installation again."
        );
        ensure!(self.native, "Approve installing native plugins first.");
        ensure!(
            self.tool.as_ref() == current.tool.as_ref().map(|t| &t.sha256),
            "The preparation tool needs separate approval."
        );
        Ok(())
    }
}

fn active(cancel: &CancellationToken) -> Result<()> {
    ensure!(!cancel.is_cancelled(), "Mod installation canceled.");
    Ok(())
}

// Read exactly the saved folders without applying migrations or saving settings.
fn saved(launcher: &Launcher) -> Result<Config> {
    let config = Config::read_saved(&launcher.base)?
        .context("Save your launcher folders before installing a mod.")?;
    #[cfg(target_os = "linux")]
    let config = {
        let mut config = config;
        crate::platform::Environment::capture().populate(&mut config)?;
        config
    };
    Ok(config)
}

#[tauri::command]
pub(crate) async fn preview_mod_install(
    state: State<'_, Launcher>,
    manifest_path: PathBuf,
    package_path: PathBuf,
    manifest: String,
    selections: Vec<String>,
) -> Reply<Preview> {
    let launcher = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        let (_guard, settings) = begin_operation(&launcher, "Another operation is in progress.")?;
        let config = reply(saved(&launcher))?;
        drop(settings);
        if launcher.runner.busy() {
            return Err("Stop the game before installing mods.".into());
        }
        reply(
            Package::open(&manifest_path, &package_path, &manifest, &selections)
                .and_then(|package| package.preview(&config)),
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

fn install(
    launcher: &Launcher,
    package: Package,
    cache: &Path,
    approval: Approval,
    cancel: &CancellationToken,
    report: &impl Fn(&'static str),
) -> Result<Summary> {
    let (_operation, settings) = begin_operation(launcher, "Another operation is in progress.")
        .map_err(anyhow::Error::msg)?;
    ensure!(
        !launcher.runner.busy(),
        "Stop the game before installing mods."
    );
    let config = saved(launcher)?;
    drop(settings);
    let preview = package.preview(&config)?;
    approval.check(&preview)?;
    active(cancel)?;
    let _installation = instance::lock_install(&preview.runtime)?;
    let work = tempfile::Builder::new()
        .prefix(".six-install-")
        .tempdir_in(&preview.runtime)?;
    let staged = stage::prepare(&package, &preview, cache, work.path(), cancel, report)?;
    active(cancel)?;
    // A long import must not keep unrelated settings edits blocked. Recheck
    // the saved targets immediately before publication under the settings lock.
    let _settings = crate::settings_write(&launcher.settings_io).map_err(anyhow::Error::msg)?;
    approval.check(&package.preview(&saved(launcher)?)?)?;
    report("installing");
    let (installed, reused) =
        transaction::commit(&preview.runtime, &staged, &preview.paths, cancel)?;
    Ok(Summary { installed, reused })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn install_mod_package(
    app: AppHandle,
    state: State<'_, Launcher>,
    manifest_path: PathBuf,
    package_path: PathBuf,
    manifest: String,
    selections: Vec<String>,
    preview: Preview,
    approve_native: bool,
    approved_tool: Option<String>,
    batch: u64,
    on_progress: Channel<Progress>,
) -> Reply<Summary> {
    let launcher = state.inner().clone();
    let cache = mod_dependencies::cache_root(&app)?;
    let lease = reply(launcher.mod_inputs.start_install(batch))?;
    async_runtime::spawn_blocking(move || {
        let report = |stage| {
            if on_progress.send(Progress { batch, stage }).is_err() {
                lease.cancel.cancel();
            }
        };
        report("checking");
        let approval = Approval {
            preview,
            native: approve_native,
            tool: approved_tool,
        };
        let package = reply(Package::open(
            &manifest_path,
            &package_path,
            &manifest,
            &selections,
        ))?;
        reply(install(
            &launcher,
            package,
            &cache,
            approval,
            &lease.cancel,
            &report,
        ))
    })
    .await
    .map_err(|error| error.to_string())?
}

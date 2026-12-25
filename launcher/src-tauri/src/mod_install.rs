mod interiors;
pub(crate) mod managed;
mod transaction;
mod trust;
pub(crate) use trust::{Trust, trust};

mod stage;
#[cfg(test)]
mod tests;
mod vehicles;

pub(crate) fn current_recipe(recipe: &mod_plan::Manifest) -> Result<bool> {
    Ok(
        recipe.matches_recipe(mod_plan::inspect(trust::VICKIMOD)?, true)?
            || recipe.matches_recipe(mod_plan::inspect(&trust::logos_19()?)?, true)?,
    )
}

use crate::{Config, Launcher, Reply, begin_operation, instance, mod_dependencies, mods, reply};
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
    previous_version: Option<String>,
    receipt_sha256: Option<String>,
    reused_assets: Vec<String>,
    repaired: Vec<String>,
    replaced: Vec<String>,
    disabled: Vec<String>,
    state_sha256: String,
    tool: Option<Tool>,
    catalog: Option<interiors::Catalog>,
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
    archive: Vec<u8>,
    version: String,
    digest: String,
    trust: Trust,
    split: bool,
    package_pins: std::collections::BTreeMap<String, String>,
    plan: Plan,
    payload: std::collections::BTreeMap<String, String>,
    catalog_path: Option<PathBuf>,
}

impl Package {
    fn digest(&self) -> &str {
        &self.digest
    }
    fn version(&self) -> &str {
        &self.version
    }
    fn is_split(&self) -> bool {
        self.split
    }

    fn open(
        manifest_path: &Path,
        package_path: &Path,
        manifest: &str,
        selections: &[String],
        catalog_path: Option<PathBuf>,
    ) -> Result<Self> {
        let mut review = mod_dependencies::review(manifest_path, package_path, Some(manifest))?;
        ensure!(
            review.trust != Trust::Unverified,
            "Only an approved VIckiMOD package can be installed. Review the publisher and signature."
        );
        let plan = mod_plan::plan_for_reuse(manifest, selections)?;
        let package_pins = review.package_pins();
        review.verify_selection(package_path, &plan)?;
        let payload = managed::payload(&review.archive, &plan)?;
        Ok(Self {
            payload,
            archive: review.archive,
            trust: review.trust,
            version: review.catalog.version().into(),
            split: review.index_sha256.is_some(),
            package_pins,
            digest: review
                .index_sha256
                .unwrap_or_else(|| review.catalog.package_digest().into()),
            plan,
            catalog_path,
        })
    }

    #[cfg(test)]
    fn preview(&self, config: &Config) -> Result<Preview> {
        self.inspect(config, &CancellationToken::new())
            .map(|(preview, _)| preview)
    }

    fn inspect(
        &self,
        config: &Config,
        cancel: &CancellationToken,
    ) -> Result<(Preview, managed::Snapshot)> {
        let runtime = mods::runner(config)?;
        crate::platform::validate_runtime(&config.paths.larp_exe)?;
        let mut snapshot = managed::Snapshot::load(runtime, cancel)?;
        let review = snapshot.review(self, runtime, cancel)?;
        let mut paths = self.plan.destinations();
        let reuse_logos = review.reused_assets.iter().any(|id| id == managed::LOGOS);
        let reuse_catalog = review
            .reused_assets
            .iter()
            .any(|id| id == managed::INTERIORS);
        let mut tools = self.plan.tools();
        let tool = tools
            .next()
            .filter(|_| !reuse_logos)
            .map(|(path, sha256)| Tool {
                path: path.to_owned(),
                sha256: sha256.to_owned(),
            });
        ensure!(tools.next().is_none(), "Multiple tools are unsupported.");
        let scan = !reuse_catalog && self.plan.catalog_generator().is_some();
        let game = if scan || tool.is_some() {
            game_folder(config, scan, tool.is_some())?
        } else {
            config.paths.game_dir.clone()
        };
        if !game.as_os_str().is_empty()
            && let Ok(folder) = game.canonicalize()
        {
            let root = runtime.canonicalize()?;
            ensure!(
                !root.starts_with(&folder) && !folder.starts_with(root.join("mods")),
                "Choose separate game and runtime folders."
            );
        }
        let game_dir = (tool.is_some() || scan).then_some(game);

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
        for path in &mut paths {
            if let Some(parked) = review
                .disabled
                .iter()
                .find(|p| p.rsplit_once('.').is_some_and(|(base, _)| base == path))
            {
                path.clone_from(parked);
            }
        }
        Ok((
            Preview {
                previous_version: review.previous_version,
                receipt_sha256: snapshot.receipt_digest(),
                reused_assets: review.reused_assets,
                replaced: review.replaced,
                repaired: review.repaired,
                disabled: review.disabled,
                state_sha256: review.state_sha256,
                trust: self.trust,
                runtime: runtime.to_path_buf(),
                game_dir,
                package_sha256: self.digest.clone(),
                inputs: self
                    .plan
                    .downloads
                    .iter()
                    .filter(|_| !reuse_logos)
                    .map(|input| input.sha256.clone())
                    .collect(),
                paths,
                tool,
                catalog: review.catalog,
            },
            snapshot,
        ))
    }
}

struct Approval {
    preview: Preview,
    native: bool,
    tool: Option<String>,
    generator: Option<String>,
}

impl Approval {
    fn check(&self, current: &Preview) -> Result<()> {
        ensure!(
            &self.preview == current,
            "The package, selection or installation folders changed. Review the installation again."
        );
        ensure!(self.native, "Approve installing native plugins first.");
        ensure!(
            self.generator.as_deref()
                == current
                    .catalog
                    .as_ref()
                    .and_then(interiors::Catalog::generator_digest),
            "The interior catalog generator needs separate approval."
        );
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

fn game_folder(config: &Config, scan: bool, import: bool) -> Result<PathBuf> {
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
    ensure!(
        crate::first_run::inspect(&target)
            .map_err(anyhow::Error::msg)?
            .as_deref()
            == Some(env!("VICKI_GAME_VERSION")),
        "Cannot confirm the supported game version for VIckiMOD."
    );
    if scan {
        interiors::check_game(&folder)?;
    }
    if import {
        vehicles::check_game(&folder)?;
    }
    Ok(folder)
}

// Only used by the two authenticated recipes. Both run in a single process
// so cancellation can reap the worker before its private tree is removed.
fn run_tool(
    mut command: std::process::Command,
    cwd: &Path,
    label: &str,
    timeout: std::time::Duration,
    cancel: &CancellationToken,
) -> Result<()> {
    use std::{
        process::Stdio,
        time::{Duration, Instant},
    };
    command
        .current_dir(cwd)
        .env_clear()
        .env("TEMP", cwd)
        .env("TMP", cwd)
        .env("TMPDIR", cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;
        command
            .env(
                "SystemRoot",
                std::env::var_os("SystemRoot").context("Missing SystemRoot.")?,
            )
            .creation_flags(CREATE_NO_WINDOW.0);
    }
    active(cancel)?;
    let mut child = command
        .spawn()
        .with_context(|| format!("Could not start {label}."))?;
    let start = Instant::now();
    let result = (|| -> Result<()> {
        loop {
            active(cancel)?;
            ensure!(start.elapsed() < timeout, "{label} timed out.");
            if let Some(status) = child.try_wait()? {
                ensure!(
                    status.success(),
                    "{label} failed ({status}). Check your original game files and available disk space."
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
    catalog_path: Option<PathBuf>,
) -> Reply<Preview> {
    let launcher = state.inner().clone();
    let cancel = reply(launcher.mod_inputs.scan())?;
    async_runtime::spawn_blocking(move || {
        let (_guard, settings) = begin_operation(&launcher, "Another operation is in progress.")?;
        let config = reply(saved(&launcher))?;
        drop(settings);
        if launcher.runner.busy() {
            return Err("Stop the game before installing mods.".into());
        }
        reply(
            Package::open(
                &manifest_path,
                &package_path,
                &manifest,
                &selections,
                catalog_path,
            )
            .and_then(|package| {
                package
                    .inspect(&config, &cancel)
                    .map(|(preview, _)| preview)
            }),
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
    let (preview, _) = package.inspect(&config, cancel)?;
    approval.check(&preview)?;
    active(cancel)?;
    let _installation = instance::lock_install(&preview.runtime)?;
    let work = tempfile::Builder::new()
        .prefix(".vickimod-install-")
        .tempdir_in(&preview.runtime)?;
    let staged = stage::prepare(&package, &preview, cache, work.path(), cancel, report)?;
    active(cancel)?;
    // A long import must not keep unrelated settings edits blocked. Recheck
    // the saved targets immediately before publication under the settings lock.
    let _settings = crate::settings_write(&launcher.settings_io).map_err(anyhow::Error::msg)?;
    let (current, snapshot) = package.inspect(&saved(launcher)?, cancel)?;
    approval.check(&current)?;
    report("installing");
    snapshot.commit(&package, &preview, staged, cancel)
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
    catalog_path: Option<PathBuf>,
    approved_generator: Option<String>,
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
            generator: approved_generator,
        };
        let package = reply(Package::open(
            &manifest_path,
            &package_path,
            &manifest,
            &selections,
            catalog_path,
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

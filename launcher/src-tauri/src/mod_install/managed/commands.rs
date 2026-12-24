use super::*;
use crate::{Config, Launcher, Reply, begin_operation, instance, mod_install::saved, reply};
use tauri::{State, async_runtime};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedPlan {
    #[serde(flatten)]
    plan: Plan,
    reused_assets: Vec<String>,
}

fn runtime(config: &Config) -> Result<&Path> {
    let root = mods::runner(config)?;
    crate::platform::validate_runtime(&config.paths.larp_exe)?;
    Ok(root)
}

#[derive(Clone, Debug)]
pub(crate) struct InstalledRelease {
    pub version: String,
    pub receipt_sha256: String,
    pub package_sha256: String,
    pub selections: Vec<String>,
    pub package_pins: BTreeMap<String, String>,
}

// Discovery only needs the local receipt. Avoid rehashing large generated
// inventories until the user selects plugins for an installation.
pub(crate) fn installed_release(
    launcher: &Launcher,
    cancel: &CancellationToken,
) -> Result<Option<InstalledRelease>> {
    let Ok(config) = saved(launcher) else {
        return Ok(None);
    };
    let Ok(root) = runtime(&config) else {
        return Ok(None);
    };
    Ok(
        receipt::read(root, cancel)?.and_then(|(receipt_sha256, record)| {
            (!record.selections.is_empty()).then_some(InstalledRelease {
                version: record.version,
                receipt_sha256,
                package_sha256: record.package_sha256,
                selections: record.selections,
                package_pins: record.package_pins,
            })
        }),
    )
}

#[tauri::command]
pub(crate) async fn managed_mod_status(state: State<'_, Launcher>) -> Reply<Option<Status>> {
    let launcher = state.inner().clone();
    let cancel = reply(launcher.mod_inputs.scan())?;
    async_runtime::spawn_blocking(move || {
        reply((|| {
            // A ZIP and its dependencies can still be reviewed before setup.
            let Ok(config) = saved(&launcher) else {
                return Ok(None);
            };
            let Ok(root) = runtime(&config) else {
                return Ok(None);
            };
            let snapshot = Snapshot::load(root, &cancel)?;
            snapshot.status(root, mods::extra_dir(&config)?.as_deref())
        })())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn plan_managed_mod_install(
    state: State<'_, Launcher>,
    manifest_path: PathBuf,
    package_path: PathBuf,
    manifest: String,
    selections: Vec<String>,
) -> Reply<ManagedPlan> {
    let launcher = state.inner().clone();
    let cancel = reply(launcher.mod_inputs.scan())?;
    async_runtime::spawn_blocking(move || {
        reply((|| {
            let mut package =
                Package::open(&manifest_path, &package_path, &manifest, &selections, None)?;
            let config = saved(&launcher)?;
            let snapshot = Snapshot::load(runtime(&config)?, &cancel)?;
            let reused_assets = snapshot.reuse_package(&package)?;
            package.plan.show_reuse(&reused_assets);
            Ok(ManagedPlan {
                plan: package.plan,
                reused_assets,
            })
        })())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(super) enum Removal {
    All { remove_data: bool },
    Plugins { ids: Vec<String>, remove_data: bool },
    Retained(Vec<String>),
}

pub(super) fn uninstall(
    launcher: &Launcher,
    preview: Status,
    request: Removal,
    cancel: &CancellationToken,
) -> Result<Removed> {
    let (_operation, settings) = begin_operation(launcher, "Another operation is in progress.")
        .map_err(anyhow::Error::msg)?;
    ensure!(
        !launcher.runner.busy(),
        "Stop the game before uninstalling mods."
    );
    let config = saved(launcher)?;
    drop(settings);
    let root = runtime(&config)?;
    ensure!(
        root == preview.runtime,
        "The runtime changed. Review VIckiMOD again."
    );
    let _installation = instance::lock_install(root)?;
    let snapshot = Snapshot::load(root, cancel)?;
    let _settings = crate::settings_write(&launcher.settings_io).map_err(anyhow::Error::msg)?;
    let current = saved(launcher)?;
    ensure!(
        runtime(&current)? == root
            && snapshot
                .status(root, mods::extra_dir(&current)?.as_deref())?
                .as_ref()
                == Some(&preview),
        "The installation changed. Review VIckiMOD again."
    );
    let work = tempfile::Builder::new()
        .prefix(".vickimod-uninstall-")
        .tempdir_in(root)?;
    match request {
        Removal::Plugins { ids, remove_data } => {
            snapshot.remove_plugins(&preview, &ids, remove_data, work.path(), cancel)
        }
        Removal::All { remove_data } => snapshot.remove(&preview, remove_data, work.path(), cancel),
        Removal::Retained(ids) => snapshot.remove_retained(&preview, &ids, work.path(), cancel),
    }
}

#[tauri::command]
pub(crate) async fn uninstall_mod_package(
    state: State<'_, Launcher>,
    preview: Status,
    remove_data: bool,
    batch: u64,
) -> Reply<Removed> {
    run_removal(state, preview, Removal::All { remove_data }, batch).await
}

// A missing or empty selection must never turn a plugin request into a full
// uninstall. Only the separate full-uninstall command can request that.
#[tauri::command]
pub(crate) async fn remove_mod_plugins(
    state: State<'_, Launcher>,
    preview: Status,
    plugins: Vec<String>,
    remove_data: bool,
    batch: u64,
) -> Reply<Removed> {
    run_removal(
        state,
        preview,
        Removal::Plugins {
            ids: plugins,
            remove_data,
        },
        batch,
    )
    .await
}

#[tauri::command]
pub(crate) async fn remove_retained_mod_data(
    state: State<'_, Launcher>,
    preview: Status,
    plugins: Vec<String>,
    batch: u64,
) -> Reply<Removed> {
    run_removal(state, preview, Removal::Retained(plugins), batch).await
}

async fn run_removal(
    state: State<'_, Launcher>,
    preview: Status,
    request: Removal,
    batch: u64,
) -> Reply<Removed> {
    let launcher = state.inner().clone();
    let lease = reply(launcher.mod_inputs.start_install(batch))?;
    async_runtime::spawn_blocking(move || {
        reply(uninstall(&launcher, preview, request, &lease.cancel))
    })
    .await
    .map_err(|e| e.to_string())?
}

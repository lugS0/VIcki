//! User-initiated package review and input acquisition. Never extract a package,
//! run its preparation tools or write to the game, runtime or active mods folders.

mod cache;
pub(crate) mod releases;
#[cfg(test)]
mod tests;
mod transfer;

use crate::{Launcher, Reply, begin_operation, mods, reply};
use anyhow::{Context, Result, ensure};
use larp_launcher::{
    mod_plan::{self, MAX_MANIFEST_BYTES, MAX_PACKAGE_BYTES, Manifest},
    safe_name,
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tauri::{AppHandle, Manager, State, async_runtime, ipc::Channel};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Default)]
pub(crate) struct Batches(Arc<Mutex<Slot>>);

#[derive(Default)]
struct Slot {
    active: Option<(u64, CancellationToken)>,
    installing: bool,
    closing: bool,
    scan: CancellationToken,
    // The async command may still be waiting to start when Cancel arrives.
    cancelled: Option<u64>,
}

pub(crate) struct Batch {
    batches: Batches,
    id: u64,
    pub(crate) cancel: CancellationToken,
}

impl Batches {
    fn start(&self, id: u64) -> Result<Batch> {
        self.reserve(id, false)
    }

    pub(crate) fn start_install(&self, id: u64) -> Result<Batch> {
        self.reserve(id, true)
    }

    fn reserve(&self, id: u64, installing: bool) -> Result<Batch> {
        ensure!((1..1_u64 << 53).contains(&id), "Invalid transfer ID");
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(!slot.closing, "Launcher is closing.");
        ensure!(slot.active.is_none(), "A mod transfer is already running.");
        ensure!(
            slot.cancelled != Some(id),
            "Mod dependency transfer canceled."
        );
        slot.scan.cancel();
        let cancel = CancellationToken::new();
        slot.active = Some((id, cancel.clone()));
        slot.installing = installing;
        Ok(Batch {
            batches: self.clone(),
            id,
            cancel,
        })
    }

    fn cancel(&self, id: u64) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((current, token)) = &slot.active {
            if *current == id {
                token.cancel();
            }
        } else {
            slot.cancelled = Some(id);
        }
    }

    // A new selection supersedes hashing for the previous plan. It must not
    // cancel a separately approved file transfer.
    pub(crate) fn scan(&self) -> Result<CancellationToken> {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(slot.active.is_none(), "A mod transfer is already running.");
        slot.scan.cancel();
        slot.scan = CancellationToken::new();
        Ok(slot.scan.clone())
    }

    fn cancel_scan(&self) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .scan
            .cancel();
    }

    pub(crate) fn installing(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).installing
    }

    pub(crate) fn begin_close(&self, allow: impl FnOnce() -> bool) -> bool {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.installing || !allow() {
            return false;
        }
        slot.closing = true;
        slot.scan.cancel();
        if let Some((_, token)) = &slot.active {
            token.cancel();
        }
        true
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        let mut slot = self.batches.0.lock().unwrap_or_else(|e| e.into_inner());
        slot.active = None;
        slot.installing = false;
    }
}

// Only explicitly picked files or fixed digest paths in the private cache reach here.
// Reject links in parent directories and open the leaf without following a replacement.
pub(crate) fn regular_file(path: &Path) -> Result<File> {
    let parent = path.parent().context("Choose a local file.")?;
    ensure!(
        path.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(safe_name)
            && mods::check_dir(parent)?
            && mods::metadata(path)?.is_some_and(|m| m.is_file()),
        "Choose an existing regular file in a local folder."
    );
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
        };
        let file = File::options()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(path)?;
        ensure!(
            file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "Linked files are not supported."
        );
        file
    };
    #[cfg(target_os = "linux")]
    let file = {
        use rustix::fs::{Mode, OFlags, open};
        File::from(open(
            path,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )?)
    };
    ensure!(file.metadata()?.is_file(), "Choose a regular file.");
    Ok(file)
}

pub(crate) fn read_selected(path: &Path, extension: &str, limit: usize) -> Result<Vec<u8>> {
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension)),
        "Expected a .{extension} file."
    );
    let file = regular_file(path)?;
    ensure!(
        file.metadata()?.len() <= limit as u64,
        "Selected file exceeds the size limit."
    );
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= limit,
        "Selected file exceeds the size limit."
    );
    Ok(bytes)
}

#[derive(Serialize)]
pub(crate) struct Review {
    pub(crate) manifest: String,
    pub(crate) catalog: Manifest,
    pub(crate) trust: crate::mod_install::Trust,
    #[serde(skip)]
    pub(crate) archive: Vec<u8>,
    #[serde(skip)]
    index: Option<mod_plan::index::VerifiedIndex>,
    #[serde(rename = "indexSha256", skip_serializing_if = "Option::is_none")]
    pub(crate) index_sha256: Option<String>,
}

pub(crate) fn review(
    manifest_path: &Path,
    package_path: &Path,
    expected: Option<&str>,
) -> Result<Review> {
    let raw = String::from_utf8(read_selected(manifest_path, "json", MAX_MANIFEST_BYTES)?)
        .context("Expected a UTF-8 mod manifest.")?;
    let recipe = mod_plan::inspect(&raw)?;
    let trust = crate::mod_install::trust(manifest_path, &raw, &recipe);
    let mut review = if package_path
        .file_name()
        .is_some_and(|n| n == "vickimod-index.json")
    {
        use crate::mod_install::Trust;
        use sha2::{Digest, Sha256};
        ensure!(
            trust == Trust::Signed && crate::mod_install::current_recipe(&recipe)?,
            "Individual packages require a signed VIckiMOD recipe."
        );
        let text = String::from_utf8(read_selected(package_path, "json", MAX_MANIFEST_BYTES)?)?;
        let sig = String::from_utf8(read_selected(
            &package_path.with_file_name("vickimod-index.json.sig"),
            "sig",
            mod_plan::publisher::MAX_SIGNATURE_BYTES,
        )?)?;
        let index = mod_plan::index::inspect(&text, &sig, recipe.version())?;
        let catalog = index.catalog(&raw)?;
        Review {
            manifest: serde_json::to_string(&catalog)?,
            catalog,
            trust,
            archive: vec![],
            index: Some(index),
            index_sha256: Some(format!("{:x}", Sha256::digest(text.as_bytes()))),
        }
    } else {
        Review {
            manifest: raw,
            catalog: recipe,
            trust,
            archive: vec![],
            index: None,
            index_sha256: None,
        }
    };
    ensure!(
        expected.is_none_or(|text| text == review.manifest),
        "Manifest changed. Review the package again."
    );
    if review.index.is_none() {
        review.archive = read_selected(package_path, "zip", MAX_PACKAGE_BYTES)?;
        review.catalog.verify_package(&review.archive)?;
    }
    Ok(review)
}

impl Review {
    pub(crate) fn package_pins(&self) -> BTreeMap<String, String> {
        self.index
            .iter()
            .flat_map(|index| index.packages())
            .map(|p| (p.id.clone(), p.sha256.clone()))
            .collect()
    }

    // Opening the catalog never requires the combined ZIP or unselected ZIPs.
    // Resolve the approved recipe first so feature selectors imply their plugin.
    pub(crate) fn verify_selection(&mut self, path: &Path, plan: &mod_plan::Plan) -> Result<()> {
        if let Some(index) = self.index.take() {
            let ids: Vec<_> = plan
                .selections()
                .into_iter()
                .filter(|s| !s.contains('/'))
                .collect();
            self.archive = index.plan(&ids)?.assemble(&self.catalog, |file, bytes| {
                read_selected(&path.with_file_name(file), "zip", bytes)
                    .with_context(|| format!("Could not read {file}"))
            })?;
        }
        Ok(())
    }
}

/// Revalidate cache bytes while copying into a private work directory. An
/// install can never fall back to the network or use a user-supplied path.
pub(crate) fn snapshot(
    root: &Path,
    input: &mod_plan::Download,
    to: &Path,
    cancel: &CancellationToken,
) -> Result<()> {
    let mut output = File::create_new(to)?;
    let result = transfer::transfer(
        transfer::Source::Local(&root.join(&input.sha256)),
        input,
        &mut output,
        cancel,
        |_| {},
    );
    ensure!(!cancel.is_cancelled(), "Mod installation canceled.");
    result.context("Dependency unavailable or changed. Check the package inputs again.")
}

pub(crate) fn cache_root(app: &AppHandle) -> Reply<PathBuf> {
    Ok(app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("vickimod-mod-inputs-v1"))
}

#[tauri::command]
pub(crate) async fn review_mod_package(
    state: State<'_, Launcher>,
    manifest_path: PathBuf,
    package_path: PathBuf,
) -> Reply<Review> {
    let launcher = state.inner().clone();
    launcher.mod_inputs.cancel_scan();
    async_runtime::spawn_blocking(move || {
        let (_guard, settings) = begin_operation(&launcher, "Another operation is in progress.")?;
        drop(settings);
        reply(review(&manifest_path, &package_path, None))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn mod_dependency_status(
    app: AppHandle,
    state: State<'_, Launcher>,
    manifest: String,
    selections: Vec<String>,
) -> Reply<cache::Status> {
    let root = cache_root(&app)?;
    let cancel = reply(state.mod_inputs.scan())?;
    async_runtime::spawn_blocking(move || {
        reply(cache::status(&root, &manifest, &selections, &cancel))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) fn cancel_mod_review(state: State<'_, Launcher>) {
    state.mod_inputs.cancel_scan();
}

#[derive(Serialize)]
pub(crate) struct Progress {
    batch: u64,
    sha256: String,
    stage: &'static str,
    bytes: u64,
    total: u64,
    index: usize,
    count: usize,
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn prepare_mod_dependencies(
    app: AppHandle,
    state: State<'_, Launcher>,
    manifest_path: PathBuf,
    package_path: PathBuf,
    manifest: String,
    selections: Vec<String>,
    local_files: BTreeMap<String, PathBuf>,
    approved_downloads: Vec<String>,
    batch: u64,
    on_progress: Channel<Progress>,
) -> Reply<cache::Summary> {
    let root = cache_root(&app)?;
    let launcher = state.inner().clone();
    let lease = reply(launcher.mod_inputs.start(batch))?;
    async_runtime::spawn_blocking(move || {
        let (_guard, settings) = begin_operation(&launcher, "Another operation is in progress.")?;
        drop(settings);
        if launcher.runner.busy() {
            return Err("Stop the game before preparing mod dependencies.".into());
        }
        let request = cache::Request {
            manifest_path,
            package_path,
            manifest,
            selections,
            local_files,
            approved_downloads,
        };
        let result = cache::prepare(&root, request, &lease, |progress| {
            if on_progress.send(progress).is_err() {
                lease.cancel.cancel();
            }
        });
        reply(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) fn cancel_mod_dependencies(state: State<'_, Launcher>, batch: u64) {
    state.mod_inputs.cancel(batch);
}

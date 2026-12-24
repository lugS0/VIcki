//! User-initiated discovery and verified ZIP cache for lugS0/VIckiMOD.
//! Only the existing preview and installation commands can change a runtime.
mod github;
#[cfg(test)]
mod tests;
mod updates;

use super::{
    Batch, Progress, Review, review,
    transfer::{self, Source},
};
use crate::{Launcher, Reply, begin_operation, mods, reply};
use anyhow::{Context, Result, ensure};
use larp_launcher::mod_plan::{self, Download};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager, State, async_runtime, ipc::Channel};
use tokio_util::sync::CancellationToken;

const BASE: &str = "https://github.com/lugS0/VIckiMOD/releases/download";
const INDEX: &str = "vickimod-index.json";
const MANIFEST: &str = "vicki-mod.json";
const CANCELLED: &str = "Mod dependency transfer canceled.";
const CHANGED: &str = "The VIckiMOD download plan changed. Review the packages again.";
const INVALID: &str = "Invalid VIckiMOD release metadata.";

struct Metadata {
    version: String,
    notes: String,
    index: Vec<u8>,
    index_sig: Vec<u8>,
    manifest: Vec<u8>,
    manifest_sig: Vec<u8>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Release {
    manifest_path: PathBuf,
    package_path: PathBuf,
    review: Review,
    notes: String,
    update: Option<updates::Update>,
}

#[derive(Serialize)]
struct Item {
    id: String,
    file: String,
    bytes: u64,
    sha256: String,
    cached: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Selection {
    packages: Vec<Item>,
    download_bytes: u64,
}

fn root(app: &AppHandle) -> Reply<PathBuf> {
    Ok(app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("vickimod-mod-packages-v1"))
}

fn directory(root: &Path, hash: &str) -> Result<PathBuf> {
    ensure!(
        hash.len() == 64
            && hash
                .bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f')),
        INVALID
    );
    Ok(root.join(hash))
}

fn open(dir: &Path, hash: &str) -> Result<Release> {
    let manifest_path = dir.join(MANIFEST);
    let package_path = dir.join(INDEX);
    let review = review(&manifest_path, &package_path, None).context(INVALID)?;
    ensure!(review.index_sha256.as_deref() == Some(hash), CHANGED);
    Ok(Release {
        manifest_path,
        package_path,
        review,
        notes: String::new(),
        update: None,
    })
}

// Verify both signatures, the recipe and tag in private staging. Publish
// only fixed filenames. Reopening a release also repairs damaged metadata.
fn cache_metadata(root: &Path, meta: Metadata, cancel: &CancellationToken) -> Result<Release> {
    ensure!(!cancel.is_cancelled(), CANCELLED);
    if !mods::check_dir(root)? {
        fs::create_dir_all(root)?;
    }
    ensure!(mods::check_dir(root)?, "Mod cache is unavailable.");
    let hash = format!("{:x}", Sha256::digest(&meta.index));
    let dir = directory(root, &hash)?;
    let staging = tempfile::Builder::new()
        .prefix(".metadata-")
        .tempdir_in(root)?;
    let documents = [
        (INDEX, meta.index),
        ("vickimod-index.json.sig", meta.index_sig),
        (MANIFEST, meta.manifest),
        ("vicki-mod.json.sig", meta.manifest_sig),
    ];
    for (name, data) in &documents {
        fs::File::create_new(staging.path().join(name))?.write_all(data)?;
    }
    let checked = open(staging.path(), &hash)?;
    ensure!(checked.review.catalog.version() == meta.version, INVALID);
    ensure!(!cancel.is_cancelled(), CANCELLED);
    if !mods::check_dir(&dir)? {
        mods::rename_new(staging.path(), &dir)?;
    } else if let Ok(existing) = open(&dir, &hash) {
        return Ok(existing);
    } else {
        for (name, data) in documents {
            let path = dir.join(name);
            ensure!(mods::metadata(&path)?.is_none_or(|m| m.is_file()), INVALID);
            let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
            temp.write_all(&data)?;
            temp.persist(path)?;
        }
    }
    open(&dir, &hash)
}

fn input(version: &str, item: &Item) -> Download {
    Download {
        sha256: item.sha256.clone(),
        bytes: item.bytes,
        url: format!("{BASE}/v{version}/{}", item.file),
    }
}

fn selection(
    dir: &Path,
    hash: &str,
    choices: &[String],
    cancel: &CancellationToken,
) -> Result<(String, Selection)> {
    ensure!(!cancel.is_cancelled(), CANCELLED);
    let mut checked = open(dir, hash)?.review;
    let version = checked.catalog.version().to_owned();
    let plan = mod_plan::plan_for_reuse(&checked.manifest, choices)?;
    let ids: Vec<_> = plan
        .selections()
        .into_iter()
        .filter(|id| !id.contains('/'))
        .collect();
    let downloads = checked.index.take().context(INVALID)?.plan(&ids)?;
    let mut packages = vec![];
    let mut download_bytes = 0;
    let mut total = 0;
    for p in downloads.packages() {
        total += p.bytes;
        ensure!(
            total <= mod_plan::MAX_PACKAGE_BYTES as u64,
            "Split download exceeds package limit"
        );
        let mut item = Item {
            id: p.id.clone(),
            file: p.file.clone(),
            bytes: p.bytes,
            sha256: p.sha256.clone(),
            cached: false,
        };
        let path = dir.join(&item.file);
        if let Some(meta) = mods::metadata(&path)? {
            ensure!(meta.is_file(), "Expected a regular mod cache file.");
            item.cached =
                transfer::verify_cached(&path, &input(&version, &item), cancel, |_| {}).is_ok();
        }
        ensure!(!cancel.is_cancelled(), CANCELLED);
        if !item.cached {
            download_bytes += item.bytes;
        }
        packages.push(item);
    }
    Ok((
        version,
        Selection {
            packages,
            download_bytes,
        },
    ))
}

fn approved(plan: &Selection, hashes: &[String]) -> Result<()> {
    let mut missing: Vec<_> = plan
        .packages
        .iter()
        .filter(|p| !p.cached)
        .map(|p| &p.sha256)
        .collect();
    let mut given: Vec<_> = hashes.iter().collect();
    missing.sort_unstable();
    given.sort_unstable();
    ensure!(!given.is_empty() && given == missing, CHANGED);
    Ok(())
}

fn download<'a>(
    dir: &Path,
    hash: &str,
    choices: &[String],
    hashes: &[String],
    batch: &Batch,
    mut source: impl FnMut(&str) -> Source<'a>,
    mut report: impl FnMut(Progress),
) -> Result<()> {
    let cancel = &batch.cancel;
    let (version, plan) = selection(dir, hash, choices, cancel)?;
    approved(&plan, hashes)?;
    for (i, item) in plan.packages.iter().filter(|p| !p.cached).enumerate() {
        ensure!(!cancel.is_cancelled(), CANCELLED);
        let mut progress = |stage, bytes| {
            report(Progress {
                batch: batch.id,
                stage,
                sha256: item.sha256.clone(),
                bytes,
                total: item.bytes,
                index: i + 1,
                count: hashes.len(),
            })
        };
        let mut temp = tempfile::Builder::new().prefix(".zip-").tempfile_in(dir)?;
        transfer::transfer(
            source(&item.file),
            &input(&version, item),
            temp.as_file_mut(),
            cancel,
            |n| progress("download", n),
        )?;
        temp.as_file().sync_all()?;
        ensure!(!cancel.is_cancelled(), CANCELLED);
        let path = dir.join(&item.file);
        ensure!(
            mods::check_dir(dir)? && mods::metadata(&path)?.is_none_or(|m| m.is_file()),
            CHANGED
        );
        temp.persist(path)
            .context("Could not save the verified mod input.")?;
        progress("verified", item.bytes);
    }
    // Recheck the full selection including hits. No automatic download if a
    // cached member changed while another one was in transit.
    ensure!(!cancel.is_cancelled(), CANCELLED);
    let mut checked = open(dir, hash)?.review;
    let plan = mod_plan::plan_for_reuse(&checked.manifest, choices)?;
    checked.verify_selection(&dir.join(INDEX), &plan)?;
    ensure!(!cancel.is_cancelled(), CANCELLED);
    Ok(())
}

fn check_version(version: &str, installed: Option<&str>) -> Result<()> {
    if let Some(current) = installed {
        ensure!(
            semver::Version::parse(version)? >= semver::Version::parse(current)?,
            "A newer version of VIckiMOD is already installed."
        );
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn discover_vickimod(
    app: AppHandle,
    state: State<'_, Launcher>,
) -> Reply<Option<Release>> {
    let root = root(&app)?;
    let launcher = state.inner().clone();
    let cancel = reply(launcher.mod_inputs.scan())?;
    async_runtime::spawn_blocking(move || {
        reply((|| {
            let Some(meta) = github::discover(&cancel)? else {
                return Ok(None);
            };
            let installed =
                crate::mod_install::managed::commands::installed_release(&launcher, &cancel)?;
            Ok(Some(updates::prepare(
                &root,
                meta,
                installed.as_ref(),
                &cancel,
            )?))
        })())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn plan_vickimod_packages(
    app: AppHandle,
    state: State<'_, Launcher>,
    index_sha256: String,
    selections: Vec<String>,
) -> Reply<Selection> {
    let dir = reply(directory(&root(&app)?, &index_sha256))?;
    let cancel = reply(state.mod_inputs.scan())?;
    async_runtime::spawn_blocking(move || {
        reply(selection(&dir, &index_sha256, &selections, &cancel).map(|(_, plan)| plan))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn download_vickimod_packages(
    app: AppHandle,
    state: State<'_, Launcher>,
    index_sha256: String,
    selections: Vec<String>,
    approved_downloads: Vec<String>,
    batch: u64,
    on_progress: Channel<Progress>,
) -> Reply<()> {
    let dir = reply(directory(&root(&app)?, &index_sha256))?;
    let launcher = state.inner().clone();
    let lease = reply(launcher.mod_inputs.start(batch))?;
    async_runtime::spawn_blocking(move || {
        let (_guard, settings) = begin_operation(&launcher, "Another operation is in progress.")?;
        drop(settings);
        if launcher.runner.busy() {
            return Err("Stop the game before preparing mod dependencies.".into());
        }
        reply(download(
            &dir,
            &index_sha256,
            &selections,
            &approved_downloads,
            &lease,
            |_| Source::Network,
            |p| {
                if on_progress.send(p).is_err() {
                    lease.cancel.cancel();
                }
            },
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

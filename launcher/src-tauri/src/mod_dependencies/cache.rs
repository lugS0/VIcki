//! Only validated, content-addressed inputs live here. A digest is both the
//! approval key and the filename. Never use the remote name for storage.
use super::{
    Batch, Progress, review,
    transfer::{self, Source},
};
use crate::mods;
use anyhow::{Context, Result, ensure};
use larp_launcher::mod_plan::{Download, plan};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

#[derive(Serialize, Default)]
pub(crate) struct Status {
    pub(super) cached: Vec<String>,
    pub(super) manual: Vec<String>,
}

#[derive(Default, Serialize, Debug)]
pub(crate) struct Summary {
    pub(super) verified: usize,
    pub(super) imported: usize,
    pub(super) downloaded: usize,
    pub(super) reused: usize,
}

pub(super) struct Request {
    pub manifest_path: PathBuf,
    pub package_path: PathBuf,
    pub manifest: String,
    pub selections: Vec<String>,
    pub local_files: BTreeMap<String, PathBuf>,
    pub approved_downloads: Vec<String>,
}

fn selected(text: &str, selections: &[String]) -> Result<Vec<Download>> {
    let inputs = plan(text, selections)?.downloads;
    ensure!(inputs.len() <= 64, "Select at most 64 distinct mod inputs.");
    ensure!(
        inputs.iter().all(|d| d.bytes <= transfer::MAX_INPUT_BYTES),
        "A mod input exceeds the 2 GiB limit."
    );
    ensure!(
        inputs.iter().map(|d| d.bytes).sum::<u64>() <= 4 * 1024 * 1024 * 1024,
        "Selected inputs exceed the 4 GiB transfer limit."
    );
    Ok(inputs)
}

fn candidate(path: &Path) -> Result<bool> {
    let Some(meta) = mods::metadata(path)? else {
        return Ok(false);
    };
    ensure!(meta.is_file(), "Expected a regular mod cache file.");
    Ok(true)
}

pub(super) fn status(
    root: &Path,
    text: &str,
    selections: &[String],
    cancel: &CancellationToken,
) -> Result<Status> {
    ensure!(!cancel.is_cancelled(), "Dependency review canceled.");
    let inputs = selected(text, selections)?;
    let present = mods::check_dir(root)?;
    let mut result = Status::default();
    for input in inputs {
        if !transfer::automatic(&input.url) {
            result.manual.push(input.sha256.clone());
        }
        let path = root.join(&input.sha256);
        if present
            && candidate(&path)?
            && transfer::verify_cached(&path, &input, cancel, |_| {}).is_ok()
        {
            result.cached.push(input.sha256);
        }
        ensure!(!cancel.is_cancelled(), "Dependency review canceled.");
    }
    Ok(result)
}

fn check_choices(request: &Request, inputs: &[Download]) -> Result<()> {
    let mut choices = BTreeSet::new();
    for key in request.local_files.keys() {
        ensure!(
            inputs.iter().any(|d| &d.sha256 == key),
            "Unexpected local input."
        );
        choices.insert(key);
    }
    for key in &request.approved_downloads {
        ensure!(choices.insert(key), "Conflicting mod input choices.");
        ensure!(
            inputs
                .iter()
                .any(|d| &d.sha256 == key && transfer::automatic(&d.url)),
            "Select a local file for this dependency."
        );
    }
    Ok(())
}

fn active(batch: &Batch) -> Result<()> {
    ensure!(
        !batch.cancel.is_cancelled(),
        "Mod dependency transfer canceled."
    );
    Ok(())
}

pub(super) fn prepare(
    root: &Path,
    request: Request,
    batch: &Batch,
    mut progress: impl FnMut(Progress),
) -> Result<Summary> {
    // Recompute from the reviewed bytes. Never accept a URL or destination from the UI.
    active(batch)?;
    let inputs = selected(&request.manifest, &request.selections)?;
    check_choices(&request, &inputs)?;
    progress(Progress {
        batch: batch.id,
        stage: "package",
        sha256: String::new(),
        index: 0,
        count: inputs.len(),
        bytes: 0,
        total: 0,
    });
    active(batch)?;
    let mut reviewed = review(
        &request.manifest_path,
        &request.package_path,
        Some(&request.manifest),
    )?;
    if reviewed.index_sha256.is_some() {
        reviewed.verify_selection(
            &request.package_path,
            &plan(&request.manifest, &request.selections)?,
        )?;
    }
    drop(reviewed);
    active(batch)?;
    let mut result = Summary::default();
    if inputs.is_empty() {
        return Ok(result);
    }
    if !mods::check_dir(root)? {
        fs::create_dir_all(root)?;
    }
    ensure!(mods::check_dir(root)?, "Mod cache is unavailable.");

    for (index, input) in inputs.iter().enumerate() {
        active(batch)?;
        let key = &input.sha256;
        let path = root.join(key);
        let mut report = |stage, bytes| {
            progress(Progress {
                batch: batch.id,
                sha256: key.clone(),
                stage,
                bytes,
                total: input.bytes,
                index: index + 1,
                count: inputs.len(),
            })
        };
        let present = candidate(&path)?;
        let local = request.local_files.get(key);
        // If the user picked a file, actually check it even when an earlier copy exists.
        if local.is_none()
            && present
            && transfer::verify_cached(&path, input, &batch.cancel, |n| report("cache", n)).is_ok()
        {
            result.reused += 1;
        } else {
            active(batch)?;
            let (source, stage) = if let Some(file) = local {
                (Source::Local(file), "import")
            } else {
                ensure!(
                    request.approved_downloads.contains(key),
                    "A cached input changed. Review the dependencies again."
                );
                (Source::Network, "download")
            };
            let mut staged = tempfile::Builder::new()
                .prefix(".input-")
                .tempfile_in(root)?;
            transfer::transfer(source, input, staged.as_file_mut(), &batch.cancel, |n| {
                report(stage, n)
            })?;
            staged.as_file().sync_all()?;
            active(batch)?;
            ensure!(mods::check_dir(root)?, "Mod cache is unavailable.");
            candidate(&path)?;
            staged
                .persist(&path)
                .context("Could not save the verified mod input.")?;
            if local.is_some() {
                result.imported += 1;
            } else {
                result.downloaded += 1;
            }
        }
        result.verified += 1;
        report("verified", input.bytes);
    }
    Ok(result)
}

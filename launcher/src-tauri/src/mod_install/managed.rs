//! Only the reviewed VIckiMOD family can use these operations. Reopen the
//! receipt, executable package and destinations at each approval boundary.
pub(crate) mod commands;
mod receipt;
#[cfg(test)]
pub(super) mod tests;

use super::{Package, Preview, Summary, interiors, stage::Staged, transaction, vehicles};
use crate::mods;
use anyhow::{Context, Result, ensure};
use larp_launcher::mod_plan::{self, Plan};
use receipt::{Entry, Receipt};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;
use transaction::Change;

pub(super) const INTERIORS: &str = "interiors/catalog";
pub(super) const LOGOS: &str = "vehicles/real-car-logos";
const NAMES: &str = "vehicles/real-car-logos/names";
const DATA: &str = "mods/vickimod/";
pub(super) const CATALOG: &str = "mods/vickimod/catalog/generated/interiors_catalog.json";
const VEHICLES: &str = "mods/vickimod/vehicle-assets/";

fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

// The runtime creates a private streaming cache alongside the flat
// inventory. Never walk or claim it, even after an explicit data removal.
fn check_unmanaged_assets(dir: &Path) -> Result<()> {
    if mods::check_dir(dir)? {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            ensure!(
                entry.file_name() == "stream" && mods::check_dir(&entry.path())?,
                "An unmanaged vehicle-assets folder already exists. Back it up and move it aside first."
            );
        }
    }
    Ok(())
}

fn component_id(choice: &str) -> &str {
    choice.split_once('/').map_or(choice, |(id, _)| id)
}

fn asset(path: &str) -> Option<&'static str> {
    match path {
        CATALOG => Some(INTERIORS),
        "mods/vickimod/vehicle-textures.vickimod" | "mods/vickimod/real-car-logos-credits.txt" => {
            Some(LOGOS)
        }
        path if path.starts_with(VEHICLES) => Some(LOGOS),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Status {
    version: String,
    package_sha256: String,
    runtime: PathBuf,
    selections: Vec<String>,
    missing: Vec<String>,
    modified: Vec<String>,
    disabled: Vec<String>,
    shared_core: bool,
    owned: usize,
    generated: usize,
    generated_plugins: Vec<String>,
    shared_data_plugins: Vec<String>,
    receipt_sha256: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Removed {
    removed: usize,
    kept: usize,
}

#[derive(Serialize)]
struct FileState {
    path: String,
    sha256: Option<String>,
}

#[derive(Default)]
struct Carried {
    selections: Vec<String>,
    paths: BTreeSet<String>,
}

#[derive(Default)]
pub(super) struct Snapshot {
    record: Option<Receipt>,
    digest: Option<String>,
    files: BTreeMap<String, FileState>,
}

impl Snapshot {
    pub(super) fn receipt_digest(&self) -> Option<String> {
        self.digest.clone()
    }

    pub(super) fn load(runtime: &Path, cancel: &CancellationToken) -> Result<Self> {
        let Some((digest, record)) = receipt::read(runtime, cancel)? else {
            return Ok(Self::default());
        };
        let mut result = Self {
            digest: Some(digest),
            ..Self::default()
        };
        let mut inspector = transaction::Inspector::default();
        for path in record.files.keys() {
            // The Mods page parks a disabled plugin alongside its active
            // location. Only an already tracked plugin can follow that move.
            let mut target = path.clone();
            if path.ends_with(".asi") || path.ends_with(".dll") {
                for suffix in [".disabled", ".off"] {
                    let parked = format!("{path}{suffix}");
                    if mods::metadata(&runtime.join(&parked))?.is_some() {
                        target = parked;
                        break;
                    }
                }
            }
            let sha256 = inspector.inspect(runtime, &target, cancel)?;
            result.files.insert(
                path.clone(),
                FileState {
                    path: target,
                    sha256,
                },
            );
        }
        result.record = Some(record);
        Ok(result)
    }

    fn disabled(&self) -> Vec<String> {
        self.files
            .iter()
            .filter(|(path, state)| **path != state.path)
            .map(|(_, state)| state.path.clone())
            .collect()
    }

    fn status(&self, runtime: &Path, extra: Option<&Path>) -> Result<Option<Status>> {
        let Some(record) = &self.record else {
            return Ok(None);
        };
        let unmanaged = self.unmanaged_plugins(runtime, extra)?;
        let mut status = Status {
            version: record.version.clone(),
            package_sha256: record.package_sha256.clone(),
            runtime: runtime.to_owned(),
            selections: record.selections.clone(),
            receipt_sha256: self
                .digest
                .clone()
                .context("Missing installation record digest.")?,
            shared_core: !unmanaged.is_empty(),
            disabled: self.disabled(),
            missing: vec![],
            modified: vec![],
            owned: 0,
            generated: 0,
            generated_plugins: vec![],
            shared_data_plugins: vec![],
        };
        for (path, entry) in &record.files {
            let current = &self.files[path];
            if entry.owned {
                status.owned += 1;
                if let Some(feature) = asset(path) {
                    status.generated += 1;
                    let plugin = component_id(feature);
                    let list = if unmanaged.contains(plugin) {
                        &mut status.shared_data_plugins
                    } else {
                        &mut status.generated_plugins
                    };
                    if !list.iter().any(|id| id == plugin) {
                        list.push(plugin.to_owned());
                    }
                }
            }
            match &current.sha256 {
                None => status.missing.push(current.path.clone()),
                Some(pin) if pin != &entry.sha256 => status.modified.push(current.path.clone()),
                _ => (),
            }
        }
        Ok(Some(status))
    }

    // Only whole, intact plugins from this exact signed index may stay in
    // place without their ZIPs. Never drop a feature of a selected plugin.
    fn carried(&self, package: &Package) -> Result<Carried> {
        let mut kept = Carried::default();
        let Some(record) = &self.record else {
            return Ok(kept);
        };
        if !package.is_split()
            || record.package_sha256 != package.digest()
            || record.version != package.version()
        {
            return Ok(kept);
        }
        for choice in &record.selections {
            let component = component_id(choice);
            if !package.plan.includes(component) {
                kept.selections.push(choice.clone());
                if let Some(path) = mod_plan::index::plugin_destination(choice) {
                    kept.paths.insert(path);
                }
            }
        }
        for path in record.files.keys() {
            if asset(path).is_some_and(|id| kept.selections.iter().any(|s| s == id)) {
                kept.paths.insert(path.clone());
            }
        }
        for path in &kept.paths {
            ensure!(
                self.files[path].sha256.as_ref() == Some(&record.files[path].sha256),
                "The installed file {path} is missing or modified. Include that plugin to review repairs."
            );
        }
        Ok(kept)
    }

    pub(super) fn reuse_package(&self, package: &Package) -> Result<Vec<String>> {
        if !package.is_split() {
            return self.reuse(&package.plan);
        }
        let kept = self.carried(package)?;
        self.reuse_with(&package.plan, &kept.selections)
    }

    fn reuse(&self, plan: &Plan) -> Result<Vec<String>> {
        self.reuse_with(plan, &[])
    }

    fn reuse_with(&self, plan: &Plan, kept: &[String]) -> Result<Vec<String>> {
        let reused = self.compatible_assets(plan, kept)?;
        ensure!(
            plan.tools_supported() || reused.iter().any(|id| id == LOGOS),
            "This package only includes the Windows importer. Use a package with a Linux importer to prepare or repair Real Car Logos, or reuse intact compatible data."
        );
        Ok(reused)
    }

    fn compatible_assets(&self, plan: &Plan, kept: &[String]) -> Result<Vec<String>> {
        let Some(record) = &self.record else {
            return Ok(vec![]);
        };
        let choices = plan.selections();
        ensure!(
            record
                .selections
                .iter()
                .all(|s| choices.contains(s) || kept.contains(s)),
            "Keep all installed components and options selected when updating VIckiMOD."
        );
        ensure!(
            !plan.includes("vehicles")
                || !record.assets.contains_key(LOGOS)
                || choices.iter().any(|id| id == LOGOS),
            "Select Real Car Logos to check retained vehicle data, or remove that data before reinstalling."
        );
        for (path, file) in &record.files {
            if asset(path).is_some_and(|id| !choices.iter().any(|s| s == id)) {
                continue;
            }
            let current = &self.files[path];
            ensure!(
                current
                    .sha256
                    .as_ref()
                    .is_none_or(|pin| *pin == file.sha256),
                "The installed file {} was modified. Back it up and move it aside before repairing.",
                current.path
            );
        }
        let mut reused = vec![];
        for (id, key) in plan.asset_keys() {
            let Some(installed) = record.assets.get(&id) else {
                continue;
            };
            if id == LOGOS && installed.inputs.len() == 2 {
                ensure!(
                    key.inputs.len() == 2,
                    "Include vehicle names to reuse or update the retained vehicle files."
                );
            }
            if id == INTERIORS && plan.catalog_generator().is_none() {
                // Explicitly chosen local JSON always gets its own validation.
                continue;
            }
            if installed == &key
                && record
                    .files
                    .iter()
                    .filter(|(p, _)| asset(p) == Some(&id))
                    .all(|(path, file)| self.files[path].sha256.as_ref() == Some(&file.sha256))
            {
                reused.push(id);
            }
        }
        Ok(reused)
    }

    pub(super) fn review(
        &mut self,
        package: &Package,
        runtime: &Path,
        cancel: &CancellationToken,
    ) -> Result<Review> {
        let plan = &package.plan;
        let reused_assets = self.reuse_package(package)?;
        let selected = plan.asset_keys();
        let mut catalog = interiors::preview(plan, package.catalog_path.as_deref())?;
        if reused_assets.iter().any(|id| id == INTERIORS) {
            catalog = None;
        }
        let mut replaced = BTreeSet::new();
        let mut repaired = BTreeSet::new();
        let mut previous_version = None;
        if let Some(record) = &self.record {
            if !record.selections.is_empty() {
                previous_version = Some(record.version.clone());
            }
            for (path, entry) in &record.files {
                let feature = asset(path);
                if feature.is_some_and(|id| !selected.contains_key(id)) {
                    continue;
                }
                let file = &self.files[path];
                let Some(pin) = &file.sha256 else {
                    repaired.insert(file.path.clone());
                    continue;
                };
                if let Some(id) = feature {
                    // Recreating the same pinned inventory to restore a
                    // missing file leaves all its other files untouched.
                    let changes = if let Some(local) = catalog
                        .as_ref()
                        .filter(|c| id == INTERIORS && c.generator_digest().is_none())
                    {
                        local.sha256 != *pin
                    } else {
                        selected[id] != record.assets[id]
                    };
                    if changes && entry.owned {
                        replaced.insert(if path.starts_with(VEHICLES) {
                            VEHICLES.into()
                        } else {
                            path.clone()
                        });
                    }
                } else if package
                    .payload
                    .get(path)
                    .is_some_and(|expected| expected != pin)
                {
                    ensure!(
                        entry.owned,
                        "A pre-existing file blocks the update at {path}."
                    );
                    replaced.insert(file.path.clone());
                }
            }
        }
        for path in plan.destinations() {
            if self.files.contains_key(&path) {
                continue;
            }
            if path == VEHICLES {
                if self
                    .record
                    .as_ref()
                    .is_none_or(|r| !r.assets.contains_key(LOGOS))
                {
                    let dir = runtime.join(VEHICLES.trim_end_matches('/'));
                    check_unmanaged_assets(&dir)?;
                }
                continue;
            }
            let sha256 = transaction::inspect(runtime, &path, cancel)?;
            if let (Some(pin), Some(expected)) = (&sha256, package.payload.get(&path)) {
                ensure!(
                    pin == expected,
                    "A different file already exists at {path}."
                );
            }
            self.files.insert(path.clone(), FileState { path, sha256 });
        }
        Ok(Review {
            catalog,
            previous_version,
            reused_assets,
            disabled: self.disabled(),
            replaced: replaced.into_iter().collect(),
            repaired: repaired.into_iter().collect(),
            state_sha256: hash(&serde_json::to_vec(&(&self.digest, &self.files))?),
        })
    }
}

pub(super) struct Review {
    pub catalog: Option<interiors::Catalog>,
    pub previous_version: Option<String>,
    pub reused_assets: Vec<String>,
    pub replaced: Vec<String>,
    pub repaired: Vec<String>,
    pub disabled: Vec<String>,
    pub state_sha256: String,
}

impl Snapshot {
    pub(super) fn commit(
        self,
        package: &Package,
        preview: &Preview,
        staged: Staged,
        cancel: &CancellationToken,
    ) -> Result<Summary> {
        let mut next = Receipt::new(package);
        let mut desired = package.payload.clone();
        desired.extend(staged.generated);
        let mut changes = Vec::new();
        if let Some(record) = &self.record {
            let kept = self.carried(package)?;
            // Rebuild the inventory from this verified index, including
            // carried plugins originally installed before pins were recorded.
            if !kept.selections.is_empty() {
                next.selections.extend(kept.selections);
                next.record_pins(package);
            }
            // A no-op change rechecks the existing file during publication.
            // A receipt alone can never stage, create or replace a plugin.
            for path in kept.paths {
                let file = &self.files[&path];
                changes.push(Change {
                    path: file.path.clone(),
                    before: file.sha256.clone(),
                    after: file.sha256.clone(),
                });
                next.files.insert(path.clone(), record.files[&path].clone());
            }
            for (id, key) in &record.assets {
                // Uninstall can keep generated data independently of the code.
                // Carry unselected, retained data through a partial reinstall.
                if !next.assets.contains_key(id) {
                    next.assets.insert(id.clone(), key.clone());
                    for (path, entry) in &record.files {
                        if asset(path) == Some(id) {
                            next.files.insert(path.clone(), entry.clone());
                        }
                    }
                } else if preview.reused_assets.contains(id) {
                    for (path, entry) in &record.files {
                        if asset(path) == Some(id) {
                            desired.insert(path.clone(), entry.sha256.clone());
                        }
                    }
                }
            }
        }
        let mut written = BTreeSet::new();
        for (path, sha256) in desired {
            let existing = self.files.get(&path);
            let target = existing.map_or(&path, |s| &s.path);
            let before = existing.and_then(|s| s.sha256.clone());
            let old = self.record.as_ref().and_then(|r| r.files.get(&path));
            let owned = before.is_none() || old.is_some_and(|f| f.owned);
            if before.as_ref() != Some(&sha256) {
                ensure!(
                    owned
                        && before
                            .as_ref()
                            .is_none_or(|pin| old.is_some_and(|f| f.sha256 == *pin)),
                    "A different file already exists at {target}."
                );
                if target != &path {
                    mods::rename_new(&staged.root.join(&path), &staged.root.join(target))?;
                }
                written.insert(if path.starts_with(VEHICLES) {
                    VEHICLES.into()
                } else {
                    target.clone()
                });
            }
            changes.push(Change {
                path: target.clone(),
                before,
                after: Some(sha256.clone()),
            });
            next.files.insert(path, Entry { sha256, owned });
        }
        if let Some(old) = &self.record {
            self.retire_obsolete(old, &next, &mut changes)?;
        }
        let installed = written.len();
        let reused = preview
            .paths
            .len()
            .checked_sub(installed)
            .context("Unexpected VIckiMOD outputs.")?;
        receipt::publish(
            &preview.runtime,
            &staged.root,
            changes,
            self.digest,
            Some(next),
            cancel,
        )?;
        Ok(Summary { installed, reused })
    }

    // Model filenames contain hashes. Replacing a verified vehicle pack can
    // retire some of them. Only include previously owned files from that
    // inventory, subject to the same recheck and rollback as replacements.
    fn retire_obsolete(
        &self,
        old: &Receipt,
        next: &Receipt,
        changes: &mut Vec<Change>,
    ) -> Result<()> {
        let updating_logos = matches!(
            (old.assets.get(LOGOS), next.assets.get(LOGOS)),
            (Some(previous), Some(current)) if previous != current
        );
        for (path, entry) in &old.files {
            if next.files.contains_key(path) {
                continue;
            }
            ensure!(
                updating_logos && path.starts_with(VEHICLES) && entry.owned,
                "Update would leave obsolete files. Review the installed options."
            );
            let before = &self.files[path].sha256;
            ensure!(
                before.as_ref().is_none_or(|pin| pin == &entry.sha256),
                "An obsolete vehicle file has been modified at {path}."
            );
            changes.push(Change {
                path: path.clone(),
                before: before.clone(),
                after: None,
            });
        }
        Ok(())
    }

    fn unmanaged_plugins(&self, runtime: &Path, extra: Option<&Path>) -> Result<BTreeSet<String>> {
        let mut unmanaged = BTreeSet::new();
        let default = runtime.join("mods");
        for folder in std::iter::once(default.as_path()).chain(extra) {
            if !mods::check_dir(folder)? {
                continue;
            }
            let local = same_file::is_same_file(folder, &default).unwrap_or(false);
            for entry in fs::read_dir(folder)? {
                let name = entry?.file_name().to_string_lossy().to_lowercase();
                let base = name
                    .strip_suffix(".off")
                    .or_else(|| name.strip_suffix(".disabled"))
                    .unwrap_or(&name);
                if base.starts_with("vickimod_")
                    && base != "vickimod_core.dll"
                    && (base.ends_with(".asi") || base.ends_with(".dll"))
                {
                    let path = format!("mods/{base}");
                    let owned = self.record.as_ref().and_then(|r| r.files.get(&path));
                    if !local
                        || !owned.is_some_and(|f| {
                            f.owned && self.files[&path].sha256.as_ref() == Some(&f.sha256)
                        })
                    {
                        unmanaged.insert(base["vickimod_".len()..base.len() - 4].to_owned());
                    }
                }
            }
        }
        Ok(unmanaged)
    }

    fn remove_retained(
        self,
        preview: &Status,
        plugins: &[String],
        work: &Path,
        cancel: &CancellationToken,
    ) -> Result<Removed> {
        let record = self.record.as_ref().context("VIckiMOD is not installed.")?;
        let mut seen = BTreeSet::new();
        ensure!(
            !plugins.is_empty()
                && plugins
                    .iter()
                    .all(|id| preview.generated_plugins.contains(id)
                        && !record.selections.contains(id)
                        && seen.insert(id)),
            "Invalid installed selection."
        );
        // No plugin paths are in scope. Only inactive generated inventories
        // can be forgotten, even if every installed plugin is selected elsewhere.
        self.remove_scoped(
            preview,
            Some((plugins, BTreeSet::new())),
            true,
            work,
            cancel,
        )
    }

    fn remove_plugins(
        self,
        preview: &Status,
        plugins: &[String],
        remove_data: bool,
        work: &Path,
        cancel: &CancellationToken,
    ) -> Result<Removed> {
        let record = self.record.as_ref().context("VIckiMOD is not installed.")?;
        let mut targets = BTreeSet::new();
        ensure!(!plugins.is_empty(), "Select at least one installed plugin.");
        for id in plugins {
            // Only compiled-in whole plugin IDs can contribute paths. This
            // excludes Core, feature selectors and caller-supplied filenames.
            let path =
                mod_plan::index::plugin_destination(id).context("Unknown installed component.")?;
            ensure!(
                record.selections.contains(id) && targets.insert(path),
                "Invalid installed selection."
            );
        }
        self.remove_scoped(preview, Some((plugins, targets)), remove_data, work, cancel)
    }

    fn remove(
        self,
        preview: &Status,
        remove_data: bool,
        work: &Path,
        cancel: &CancellationToken,
    ) -> Result<Removed> {
        self.remove_scoped(preview, None, remove_data, work, cancel)
    }

    fn remove_scoped(
        self,
        preview: &Status,
        scope: Option<(&[String], BTreeSet<String>)>,
        remove_data: bool,
        work: &Path,
        cancel: &CancellationToken,
    ) -> Result<Removed> {
        let mut record = self.record.context("VIckiMOD is not installed.")?;
        let mut changes = vec![];
        let mut kept = 0;
        let mut retained = BTreeSet::new();
        let selected = |choice: &str| {
            scope.as_ref().is_none_or(|(ids, _)| {
                let component = component_id(choice);
                ids.iter().any(|id| id == component)
            })
        };
        let targeted = |path: &str| {
            scope
                .as_ref()
                .is_none_or(|(_, paths)| paths.contains(path) || asset(path).is_some_and(selected))
        };
        let recipe = mod_plan::inspect(super::trust::VICKIMOD)?;
        let core: BTreeSet<_> = recipe
            .package_files()
            .filter(|(id, _)| *id == "core")
            .map(|(_, path)| path)
            .collect();
        for (path, file) in &record.files {
            let current = &self.files[path];
            let Some(pin) = current.sha256.as_ref() else {
                continue;
            };
            if !targeted(path)
                || !file.owned
                || pin != &file.sha256
                || (preview.shared_core && core.contains(path.as_str()))
            {
                kept += 1;
            } else if let Some(id) = asset(path)
                && (!remove_data
                    || preview
                        .shared_data_plugins
                        .iter()
                        .any(|plugin| plugin == component_id(id)))
            {
                retained.insert(id);
                kept += 1;
            } else {
                changes.push(Change {
                    path: current.path.clone(),
                    before: Some(pin.clone()),
                    after: None,
                });
            }
        }
        let removed = changes.len();
        record.selections.retain(|choice| !selected(choice));
        record.package_pins.retain(|id, _| !selected(id));
        record
            .assets
            .retain(|id, _| !selected(id) || retained.contains(id.as_str()));
        record.files.retain(|path, _| {
            !targeted(path) || asset(path).is_some_and(|id| retained.contains(id))
        });
        let next = (!record.files.is_empty()).then_some(record);
        receipt::publish(&preview.runtime, work, changes, self.digest, next, cancel)?;
        Ok(Removed { removed, kept })
    }
}

// Bind the approved package to each staged payload file, including disabled
// destinations. Bound decompression cumulatively as in the extraction pass.
pub(super) fn payload(archive: &[u8], plan: &Plan) -> Result<BTreeMap<String, String>> {
    use std::io::{self, Read};
    let mut zip = zip::ZipArchive::new(io::Cursor::new(archive))?;
    let mut remaining = mod_plan::MAX_PACKAGE_BYTES as u64;
    let mut hashes = BTreeMap::new();
    for (from, to) in plan.files() {
        let file = zip.by_name(from)?;
        let len = file.size();
        remaining = remaining
            .checked_sub(len)
            .context("Package extraction limit exceeded.")?;
        let mut hash = Sha256::new();
        ensure!(
            io::copy(&mut file.take(len + 1), &mut hash)? == len,
            "Invalid VIckiMOD package file."
        );
        hashes.insert(to.into(), format!("{:x}", hash.finalize()));
    }
    Ok(hashes)
}

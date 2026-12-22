//! Compare the complete managed selection to one verified Six Mods release.
//! A receipt can help explain changes, but only the new signed index can
//! authorize a ZIP, including one copied from a previous cache.
use super::*;
use crate::mod_install::managed::commands::InstalledRelease;
use std::collections::BTreeMap;

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum State {
    Current,
    Update,
    Rebuild,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Change {
    Changed,
    Unchanged,
    Unknown,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Update {
    installed_version: String,
    receipt_sha256: String,
    state: State,
    packages: BTreeMap<String, Change>,
}

fn compare(
    installed: &InstalledRelease,
    version: &str,
    hash: &str,
    combined: &str,
    pins: &BTreeMap<String, String>,
    previous: &BTreeMap<String, String>,
) -> Result<Update> {
    check_version(version, Some(&installed.version))?;
    let same_index = installed.package_sha256 == hash;
    let state = if installed.version != version {
        State::Update
    } else if same_index || installed.package_sha256 == combined {
        State::Current
    } else {
        State::Rebuild
    };
    let mut packages = BTreeMap::new();
    for id in installed.selections.iter().filter(|s| !s.contains('/')) {
        let new = pins.get(id).context(INVALID)?;
        let change = match previous.get(id) {
            _ if same_index => Change::Unchanged,
            Some(old) if old == new => Change::Unchanged,
            Some(_) => Change::Changed,
            None => Change::Unknown,
        };
        packages.insert(id.clone(), change);
    }
    Ok(Update {
        installed_version: installed.version.clone(),
        receipt_sha256: installed.receipt_sha256.clone(),
        state,
        packages,
    })
}

// Copy to an independent file so editing one release cannot damage another.
// Missing, unreadable or corrupt prior ZIPs stay on the normal download plan.
fn reuse_zip(
    previous: &Path,
    destination: &Path,
    expected: &Download,
    cancel: &CancellationToken,
) -> Result<()> {
    ensure!(!cancel.is_cancelled(), CANCELLED);
    if !matches!(mods::metadata(previous), Ok(Some(m)) if m.is_file() && m.len() == expected.bytes)
    {
        return Ok(());
    }
    if let Some(meta) = mods::metadata(destination)? {
        ensure!(meta.is_file(), "Expected a regular mod cache file.");
        if transfer::verify_cached(destination, expected, cancel, |_| {}).is_ok() {
            return Ok(());
        }
    }
    let dir = destination.parent().context(INVALID)?;
    ensure!(mods::check_dir(dir)?, CHANGED);
    let mut temp = tempfile::Builder::new()
        .prefix(".reuse-")
        .tempfile_in(dir)?;
    let result = transfer::transfer(
        Source::Local(previous),
        expected,
        temp.as_file_mut(),
        cancel,
        |_| {},
    );
    ensure!(!cancel.is_cancelled(), CANCELLED);
    if result.is_ok() {
        temp.as_file().sync_all()?;
        ensure!(
            mods::check_dir(dir)? && mods::metadata(destination)?.is_none_or(|m| m.is_file()),
            CHANGED
        );
        temp.persist(destination)
            .context("Could not save the verified mod input.")?;
    }
    Ok(())
}

pub(super) fn prepare(
    root: &Path,
    mut meta: Metadata,
    installed: Option<&InstalledRelease>,
    cancel: &CancellationToken,
) -> Result<Release> {
    let notes = std::mem::take(&mut meta.notes);
    let mut release = cache_metadata(root, meta, cancel)?;
    release.notes = notes;
    let Some(installed) = installed else {
        return Ok(release);
    };
    let review = &release.review;
    let hash = review.index_sha256.as_deref().context(INVALID)?;
    let version = review.catalog.version();
    let prior = directory(root, &installed.package_sha256)?;
    let available = hash != installed.package_sha256 && mods::check_dir(&prior).unwrap_or(false);
    // Older receipts may have only the signed index digest. Recover ZIP
    // identities from its authenticated cache when still available.
    let recovered = if installed.package_pins.is_empty() && available {
        open(&prior, &installed.package_sha256)
            .ok()
            .filter(|old| old.review.catalog.version() == installed.version)
            .map(|old| old.review.package_pins())
    } else {
        None
    };
    let update = compare(
        installed,
        version,
        hash,
        review.catalog.package_digest(),
        &review.package_pins(),
        recovered.as_ref().unwrap_or(&installed.package_pins),
    )?;
    if available {
        for zip in review.index.as_ref().context(INVALID)?.packages() {
            if update.packages.contains_key(&zip.id) {
                let expected = Download {
                    sha256: zip.sha256.clone(),
                    bytes: zip.bytes,
                    url: format!("{BASE}/v{version}/{}", zip.file),
                };
                reuse_zip(
                    &prior.join(&zip.file),
                    &release.package_path.with_file_name(&zip.file),
                    &expected,
                    cancel,
                )?;
            }
        }
    }
    ensure!(!cancel.is_cancelled(), CANCELLED);
    release.update = Some(update);
    Ok(release)
}

#[cfg(test)]
mod tests;

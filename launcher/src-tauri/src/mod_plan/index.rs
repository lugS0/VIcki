//! Read-only VIckiMOD release catalog. A valid index authenticates ZIP metadata
//! only. It never authorizes extraction, activation or running a package tool.
mod archives;

use super::{MAX_MANIFEST_BYTES, MAX_PACKAGE_BYTES, publisher, validate};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const NAMESPACE: &str = "vickimod-index-v1";
pub const PACKAGES: [&str; 10] = [
    "core",
    "activities",
    "coop",
    "districts",
    "gps",
    "interiors",
    "properties",
    "robberies",
    "story",
    "vehicles",
];

/// Shared by the signed catalog and the local receipt allowlist.
pub fn plugin_destination(id: &str) -> Option<String> {
    PACKAGES[1..]
        .contains(&id)
        .then(|| format!("mods/vickimod_{id}.asi"))
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Index {
    schema: u32,
    id: String,
    version: String,
    game_build: String,
    source: String,
    packages: Vec<Package>,
    launcher: Launcher,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Launcher {
    package: Asset,
    manifest: Asset,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Asset {
    file: String,
    bytes: u64,
    sha256: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub id: String,
    requires: Vec<String>,
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct VerifiedIndex(Index);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadPlan {
    version: String,
    game_build: String,
    source: String,
    downloads: Vec<Package>,
    download_bytes: u64,
}

impl DownloadPlan {
    pub fn packages(&self) -> &[Package] {
        &self.downloads
    }
}

fn asset(file: &str, expected: &str, bytes: u64, limit: usize, sha256: &str) -> Result<()> {
    ensure!(file == expected, "Expected release asset {expected}");
    ensure!(
        (1..=limit as u64).contains(&bytes),
        "Invalid size for {expected}"
    );
    validate::digest(sha256)
}

/// Supply the version from the selected release, without its leading v.
pub fn inspect(raw: &str, signature: &str, expected_version: &str) -> Result<VerifiedIndex> {
    authenticate(raw, signature, expected_version, publisher::VICKIMOD_KEY)
}

fn authenticate(
    raw: &str,
    signature: &str,
    expected_version: &str,
    key: &str,
) -> Result<VerifiedIndex> {
    ensure!(raw.len() <= MAX_MANIFEST_BYTES, "Index exceeds 256 KiB");
    publisher::verify(key, NAMESPACE, raw.as_bytes(), signature.as_bytes())?;
    let mut index: Index = serde_json::from_str(raw).context("Invalid VIckiMOD index")?;
    // Typed deserialization rejects duplicate fields, but also accepts positional arrays.
    let root: serde_json::Value = serde_json::from_str(raw)?;
    ensure!(
        root.is_object()
            && root["launcher"]["manifest"].is_object()
            && root["launcher"]["package"].is_object()
            && root["packages"]
                .as_array()
                .is_some_and(|items| items.iter().all(|p| p.is_object())),
        "Index records must be named JSON objects"
    );
    ensure!(
        index.schema == 1 && index.id == "vickimod",
        "Unsupported release index"
    );
    ensure!(
        index.game_build == env!("VICKI_GAME_VERSION"),
        "Unsupported game build"
    );
    let number = r"(?:0|[1-9][0-9]*)";
    let version = regex::Regex::new(&format!(
        r"\A{number}\.{number}\.{number}(?:-(?:beta|rc)\.{number})?\z"
    ))?;
    ensure!(
        index.version == expected_version && version.is_match(&index.version),
        "Unexpected VIckiMOD version"
    );
    ensure!(
        index.source.len() == 40
            && index
                .source
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "Expected a release commit, previews are unsupported"
    );
    for (entry, file, limit) in [
        (
            &index.launcher.package,
            "vickimod-win64.zip",
            MAX_PACKAGE_BYTES,
        ),
        (
            &index.launcher.manifest,
            "vicki-mod.json",
            MAX_MANIFEST_BYTES,
        ),
    ] {
        asset(&entry.file, file, entry.bytes, limit, &entry.sha256)?;
    }

    // Schema 1 has exactly one shared prerequisite. Canonical order makes
    // missing, duplicate and unsupported packages fail the same inventory check.
    ensure!(
        index.packages.len() == PACKAGES.len(),
        "Unexpected package count"
    );
    index
        .packages
        .sort_by_key(|p| PACKAGES.iter().position(|id| *id == p.id));
    for (package, id) in index.packages.iter().zip(PACKAGES) {
        ensure!(package.id == id, "Expected package {id}");
        let requires: &[&str] = if id == "core" { &[] } else { &["core"] };
        ensure!(
            package.requires == requires,
            "Invalid prerequisites for {id}"
        );
        asset(
            &package.file,
            &format!("vickimod-{id}-win64.zip"),
            package.bytes,
            MAX_PACKAGE_BYTES,
            &package.sha256,
        )?;
    }
    Ok(VerifiedIndex(index))
}

impl VerifiedIndex {
    pub fn packages(&self) -> &[Package] {
        &self.0.packages
    }

    /// The installer separately authenticates the manifest and checks it
    /// against its built-in recipe before using this expanded catalog.
    pub fn catalog(&self, raw: &str) -> Result<super::Manifest> {
        use sha2::{Digest, Sha256};
        let launcher = &self.0.launcher;
        ensure!(
            raw.len() as u64 == launcher.manifest.bytes
                && format!("{:x}", Sha256::digest(raw.as_bytes())) == launcher.manifest.sha256,
            "The launcher manifest does not match the signed index."
        );
        let mut recipe = super::inspect(raw)?;
        ensure!(
            recipe.id == self.0.id
                && recipe.version == self.0.version
                && recipe.game_build == self.0.game_build
                && recipe.package.file == launcher.package.file
                && recipe.package.sha256 == launcher.package.sha256,
            "The index and launcher recipe describe different releases."
        );
        // The release manifest already owns Core and both data preparation
        // recipes. The remaining plugins can only add their own native ASI.
        for (id, name) in [
            ("activities", "VIckiMOD Activities"),
            ("coop", "VIckiMOD Co-op"),
            ("districts", "VIckiMOD Districts"),
            ("gps", "VIckiMOD GPS"),
            ("properties", "VIckiMOD Properties"),
            ("robberies", "VIckiMOD Robberies"),
            ("story", "VIckiMOD Story"),
        ] {
            recipe.components.push(super::Component {
                id: id.into(),
                name: name.into(),
                requires: vec!["core".into()],
                install: vec![super::FileMapping {
                    from: format!("optional/vickimod_{id}.asi"),
                    to: plugin_destination(id).context("Unsupported plugin")?,
                }],
                features: vec![],
            });
        }
        validate::manifest(&mut recipe)?;
        Ok(recipe)
    }

    pub fn plan(self, selections: &[String]) -> Result<DownloadPlan> {
        let mut index = self.0;
        ensure!(
            (1..=PACKAGES.len()).contains(&selections.len()),
            "Select one or more packages"
        );
        let mut selected = BTreeSet::new();
        for id in selections {
            ensure!(PACKAGES.contains(&id.as_str()), "Unknown package");
            ensure!(selected.insert(id.clone()), "Duplicate package selection");
        }
        // The verified inventory is ordered with prerequisites first.
        for package in index.packages.iter().rev() {
            if selected.contains(package.id.as_str()) {
                selected.extend(package.requires.iter().cloned());
            }
        }
        let mut download_bytes = 0u64;
        index.packages.retain(|p| selected.contains(p.id.as_str()));
        for package in &index.packages {
            download_bytes = download_bytes
                .checked_add(package.bytes)
                .context("Download size overflow")?;
        }
        Ok(DownloadPlan {
            version: index.version,
            game_build: index.game_build,
            source: index.source,
            downloads: index.packages,
            download_bytes,
        })
    }
}

#[cfg(test)]
mod tests;

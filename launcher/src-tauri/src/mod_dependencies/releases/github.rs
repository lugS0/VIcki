//! On-demand discovery only. The caller authenticates both documents before
//! exposing any catalog data. No URL from the API or a manifest is requested.
use super::{BASE, CANCELLED, INDEX, INVALID, MANIFEST, Metadata};
use crate::mod_dependencies::transfer;
use anyhow::{Context, Result, anyhow, ensure};
use larp_launcher::mod_plan::{
    MAX_MANIFEST_BYTES, MAX_PACKAGE_BYTES, index::PACKAGES, publisher::MAX_SIGNATURE_BYTES,
};
use reqwest::{Client, RequestBuilder, StatusCode, redirect::Policy};
use semver::Version;
use serde::Deserialize;
use std::{collections::BTreeMap, time::Duration};
use tokio_util::sync::CancellationToken;

const API: &str = "https://api.github.com/repos/lugS0/VIckiMOD/releases?per_page=100";
const INDEX_SIG: &str = "vickimod-index.json.sig";
const MANIFEST_SIG: &str = "vicki-mod.json.sig";
const FAILED: &str = "Could not check VIckiMOD releases on GitHub.";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    body: Option<String>,
    draft: bool,
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: usize,
    state: String,
}

fn split_package(name: &str) -> bool {
    name.strip_prefix("vickimod-")
        .and_then(|s| s.strip_suffix("-win64.zip"))
        .is_some_and(|id| PACKAGES.contains(&id))
}

fn candidate(release: &Release, include_rc: bool) -> Option<Version> {
    let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
    if release.draft || !version.build.is_empty() {
        return None;
    }
    if release.prerelease {
        if !include_rc {
            return None;
        }
        version.pre.strip_prefix("rc.")?.parse::<u64>().ok()?;
    } else if !version.pre.is_empty() {
        return None;
    }
    // Legacy combined-only releases have no index. A partial split release
    // must still win selection and fail validation instead of downgrading.
    release
        .assets
        .iter()
        .any(|a| {
            a.name.eq_ignore_ascii_case(INDEX)
                || a.name.eq_ignore_ascii_case(INDEX_SIG)
                || split_package(&a.name.to_ascii_lowercase())
        })
        .then_some(version)
}

struct Selected {
    version: Version,
    sizes: BTreeMap<String, usize>,
    notes: String,
}

fn select(raw: &[u8], include_rc: bool) -> Result<Option<Selected>> {
    let releases: Vec<Release> = serde_json::from_slice(raw).map_err(|_| anyhow!(INVALID))?;
    ensure!(releases.len() <= 100, INVALID);
    let Some((version, release)) = releases
        .iter()
        .filter_map(|r| Some((candidate(r, include_rc)?, r)))
        .max_by(|a, b| a.0.cmp(&b.0))
    else {
        return Ok(None);
    };
    ensure!(
        releases
            .iter()
            .filter(|r| r.tag_name == release.tag_name)
            .count()
            == 1,
        INVALID
    );
    let mut sizes = BTreeMap::new();
    for asset in &release.assets {
        let name = &asset.name;
        let limit = match name.as_str() {
            INDEX | MANIFEST => MAX_MANIFEST_BYTES,
            INDEX_SIG | MANIFEST_SIG => MAX_SIGNATURE_BYTES,
            "SHA256SUMS.txt" => 64 * 1024,
            "vickimod-win64.zip" => MAX_PACKAGE_BYTES,
            _ => {
                ensure!(split_package(name), INVALID);
                MAX_PACKAGE_BYTES
            }
        };
        ensure!(
            asset.state == "uploaded"
                && (1..=limit).contains(&asset.size)
                && asset.browser_download_url == format!("{BASE}/v{version}/{name}")
                && sizes.insert(name.clone(), asset.size).is_none(),
            INVALID
        );
    }
    ensure!(
        [INDEX, INDEX_SIG, MANIFEST, MANIFEST_SIG]
            .iter()
            .all(|name| sizes.contains_key(*name))
            && PACKAGES
                .iter()
                .all(|id| sizes.contains_key(&format!("vickimod-{id}-win64.zip"))),
        INVALID
    );
    // GitHub release prose is outside the signed catalog. Keep it display-only.
    let notes = release
        .body
        .as_deref()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .take(16_384)
        .collect();
    Ok(Some(Selected {
        version,
        sizes,
        notes,
    }))
}

impl Selected {
    // This consistency check grants no authority to the unverified JSON.
    fn check_sizes(&self, index: &[u8]) -> Result<()> {
        #[derive(Deserialize)]
        struct List {
            packages: Vec<Entry>,
        }
        #[derive(Deserialize)]
        struct Entry {
            file: String,
            bytes: usize,
        }
        let list: List = serde_json::from_slice(index).map_err(|_| anyhow!(INVALID))?;
        ensure!(
            list.packages.len() == PACKAGES.len()
                && PACKAGES.iter().all(|id| {
                    let name = format!("vickimod-{id}-win64.zip");
                    list.packages
                        .iter()
                        .any(|p| p.file == name && self.sizes[&name] == p.bytes)
                }),
            INVALID
        );
        Ok(())
    }

    async fn fetch(&self, name: &str) -> Result<Vec<u8>> {
        let url = format!("{BASE}/v{}/{name}", self.version);
        let request = transfer::request(&url).map_err(|_| anyhow!(FAILED))?;
        receive(request, self.sizes[name], true).await
    }
}

async fn receive(request: RequestBuilder, limit: usize, exact: bool) -> Result<Vec<u8>> {
    // Discard reqwest error chains, which may contain signed CDN URLs.
    let mut response = request
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|_| anyhow!(FAILED))?;
    ensure!(response.status() == StatusCode::OK, FAILED);
    ensure!(
        response
            .content_length()
            .is_none_or(|n| n <= limit as u64 && (!exact || n == limit as u64)),
        INVALID
    );
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| anyhow!(FAILED))? {
        ensure!(chunk.len() <= limit - body.len(), INVALID);
        body.extend_from_slice(&chunk);
    }
    ensure!(!exact || body.len() == limit, INVALID);
    Ok(body)
}

async fn lookup() -> Result<Option<Metadata>> {
    let request = Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .user_agent(concat!("VIcki-Launcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| anyhow!(FAILED))?
        .get(API)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("Accept-Encoding", "identity");
    let raw = receive(request, 8 * 1024 * 1024, false).await?;
    let launcher = Version::parse(crate::updater::CURRENT_VERSION).map_err(|_| anyhow!(INVALID))?;
    let Some(release) = select(&raw, !launcher.pre.is_empty())? else {
        return Ok(None);
    };
    let index = release.fetch(INDEX).await?;
    release.check_sizes(&index)?;
    Ok(Some(Metadata {
        notes: release.notes.clone(),
        version: release.version.to_string(),
        index,
        index_sig: release.fetch(INDEX_SIG).await?,
        manifest: release.fetch(MANIFEST).await?,
        manifest_sig: release.fetch(MANIFEST_SIG).await?,
    }))
}

/// Called on a blocking worker. Dropping the active request cancels pending I/O.
pub(super) fn discover(cancel: &CancellationToken) -> Result<Option<Metadata>> {
    ensure!(!cancel.is_cancelled(), CANCELLED);
    let result =
        tauri::async_runtime::block_on(cancel.run_until_cancelled(lookup())).context(CANCELLED)?;
    ensure!(!cancel.is_cancelled(), CANCELLED);
    result
}

#[cfg(test)]
mod tests;

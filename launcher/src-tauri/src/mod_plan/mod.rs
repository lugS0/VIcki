//! Schema 1. A plan describes untrusted requests, never authority to apply them.
//! No filesystem, network, process or launcher state is available to the planner.

mod assets;
pub mod index;
pub mod publisher;
mod recipe;
mod validate;
mod verify;
pub use assets::AssetKey;
pub use verify::MAX_PACKAGE_BYTES;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Manifest {
    schema: u8,
    id: String,
    version: String,
    game_build: String,
    package: Package,
    components: Vec<Component>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Package {
    file: String,
    sha256: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Component {
    id: String,
    name: String,
    #[serde(default)]
    requires: Vec<String>,
    install: Vec<FileMapping>,
    #[serde(default)]
    features: Vec<Feature>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FileMapping {
    from: String,
    to: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Feature {
    id: String,
    name: String,
    #[serde(default)]
    optional: bool,
    data_version: String,
    data_format: u32,
    estimated_output_bytes: u64,
    #[serde(default)]
    inputs: Vec<Input>,
    prepare: Vec<Step>,
    install: Output,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Input {
    id: String,
    version: String,
    #[serde(default)]
    optional: bool,
    url: String,
    bytes: u64,
    sha256: String,
    #[serde(
        default,
        rename = "requiredOutputs",
        skip_serializing_if = "Vec::is_empty"
    )]
    required_outputs: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, tag = "type", rename_all = "kebab-case")]
enum Step {
    InteriorCatalog {
        path: String,
        sha256: String,
        #[serde(rename = "linuxPath")]
        linux_path: String,
        #[serde(rename = "linuxSha256")]
        linux_sha256: String,
    },
    PackageTool {
        platform: String,
        path: String,
        sha256: String,
        #[serde(
            rename = "linuxPath",
            default,
            deserialize_with = "present_string",
            skip_serializing_if = "Option::is_none"
        )]
        linux_path: Option<String>,
        #[serde(
            rename = "linuxSha256",
            default,
            deserialize_with = "present_string",
            skip_serializing_if = "Option::is_none"
        )]
        linux_sha256: Option<String>,
        args: Vec<Argument>,
    },
    CopyZipMember {
        input: String,
        member: String,
        to: String,
    },
}

// Missing fields preserve legacy recipes. Explicit null is never a tool pin or path.
fn present_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, untagged)]
enum Argument {
    Literal {
        literal: String,
    },
    Path {
        path: ContextPath,
    },
    Input {
        input: String,
        #[serde(default, rename = "omitIfAbsent")]
        omit_if_absent: bool,
    },
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum ContextPath {
    GameDir,
    NewOutputDir,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Output {
    to: String,
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    directories: Vec<String>,
    #[serde(default)]
    required: Vec<String>,
    #[serde(default)]
    cache: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Download {
    pub sha256: String,
    pub bytes: u64,
    pub url: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    manifest: Manifest,
    platform: String,
    pub downloads: Vec<Download>,
    download_bytes: u64,
    estimated_output_bytes: u64,
    requires_tool_approval: bool,
}

pub fn inspect(text: &str) -> Result<Manifest> {
    ensure!(text.len() <= MAX_MANIFEST_BYTES, "Manifest exceeds 256 KiB");
    let mut manifest: Manifest = serde_json::from_str(text).context("Invalid mod manifest JSON")?;
    validate::object_fields(text)?;
    validate::manifest(&mut manifest)?;
    Ok(manifest)
}

pub fn plan(text: &str, selections: &[String]) -> Result<Plan> {
    let host = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    resolve(inspect(text)?, selections, &host, env!("VICKI_GAME_VERSION"))
}

fn resolve(manifest: Manifest, selections: &[String], host: &str, game: &str) -> Result<Plan> {
    resolve_inner(manifest, selections, host, game, false)
}

/// Only for the verified VIckiMOD installer. On Linux, defer the Windows
/// importer check until the installer has compared the complete inventory.
/// This does not authorize running the importer or fetching its inputs.
pub fn plan_for_reuse(text: &str, selections: &[String]) -> Result<Plan> {
    let host = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    resolve_inner(
        inspect(text)?,
        selections,
        &host,
        env!("VICKI_GAME_VERSION"),
        true,
    )
}

fn resolve_inner(
    mut manifest: Manifest,
    selections: &[String],
    host: &str,
    game: &str,
    allow_reuse: bool,
) -> Result<Plan> {
    ensure!(
        manifest.game_build == game,
        "Unsupported game build, expected {game}"
    );
    ensure!(
        (1..=512).contains(&selections.len()),
        "Select between 1 and 512 items"
    );
    let mut selected = BTreeSet::new();
    let mut requested = BTreeSet::new();
    for item in selections {
        ensure!(
            item.len() <= 194 && requested.insert(item),
            "Invalid or duplicate selection"
        );
        let parts: Vec<_> = item.split('/').collect();
        ensure!((1..=3).contains(&parts.len()), "Invalid selection");
        let c = manifest
            .components
            .iter()
            .find(|c| c.id == parts[0])
            .context("Unknown component selection")?;
        if let Some(id) = parts.get(1) {
            let f = c
                .features
                .iter()
                .find(|f| f.id == *id)
                .context("Unknown feature selection")?;
            if let Some(input) = parts.get(2) {
                ensure!(
                    f.inputs.iter().any(|i| i.id == *input)
                        || (*input == "existing"
                            && matches!(f.prepare.first(), Some(Step::InteriorCatalog { .. }))),
                    "Unknown input selection"
                );
            }
        }
        for len in 1..=parts.len() {
            selected.insert(parts[..len].join("/"));
        }
    }

    // Validation put prerequisites first. Walking backwards closes transitive dependencies.
    for c in manifest.components.iter().rev() {
        if selected.contains(&c.id) {
            selected.extend(c.requires.iter().cloned());
        }
    }
    manifest.components.retain(|c| selected.contains(&c.id));
    let mut download_bytes = 0;
    let mut estimated_output_bytes = 0;
    let mut requires_tool_approval = false;
    let mut seen = BTreeSet::new();
    let mut downloads = Vec::new();
    for c in &mut manifest.components {
        c.features
            .retain(|f| !f.optional || selected.contains(&format!("{}/{}", c.id, f.id)));
        for f in &mut c.features {
            if matches!(f.prepare.first(), Some(Step::InteriorCatalog { .. })) {
                if selected.contains(&format!("{}/{}/existing", c.id, f.id)) {
                    // The catalog is a user-selected JSON file, never a network input.
                    f.prepare.clear();
                } else {
                    ensure!(
                        matches!(host, "windows-x86_64" | "linux-x86_64"),
                        "Unsupported catalog platform"
                    );
                    requires_tool_approval = true;
                }
            }
            f.inputs.retain(|i| {
                !i.optional || selected.contains(&format!("{}/{}/{}", c.id, f.id, i.id))
            });
            for step in &mut f.prepare {
                if let Step::PackageTool {
                    platform,
                    path,
                    sha256,
                    linux_path,
                    linux_sha256,
                    args,
                } = step
                {
                    // The full manifest retains both pins for preflight. The plan
                    // exposes only the executable that the user will approve.
                    if let (Some(native), Some(pin)) = (linux_path.take(), linux_sha256.take())
                        && host == "linux-x86_64"
                    {
                        *platform = host.to_owned();
                        *path = native;
                        *sha256 = pin;
                    }
                    ensure!(
                        platform == host
                            || (allow_reuse
                                && host == "linux-x86_64"
                                && platform == "windows-x86_64"
                                && c.id == "vehicles"
                                && f.id == "real-car-logos"),
                        "Feature {}/{} requires {platform}",
                        c.id,
                        f.id
                    );
                    requires_tool_approval = true;
                    args.retain(|arg| match arg {
                        Argument::Input { input, .. } => f.inputs.iter().any(|i| &i.id == input),
                        _ => true,
                    });
                }
            }
            estimated_output_bytes += f.estimated_output_bytes;
            for input in &mut f.inputs {
                f.install.required.append(&mut input.required_outputs);
                if seen.insert(&input.sha256) {
                    download_bytes += input.bytes;
                    downloads.push(Download {
                        sha256: input.sha256.clone(),
                        bytes: input.bytes,
                        url: input.url.clone(),
                    });
                }
            }
        }
    }
    Ok(Plan {
        manifest,
        platform: host.to_owned(),
        downloads,
        download_bytes,
        estimated_output_bytes,
        requires_tool_approval,
    })
}

#[cfg(test)]
mod tests;

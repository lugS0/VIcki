//! Compatibility is a property of the data and selected inputs. Rebuilding
//! binaries alone does not invalidate an installed catalog or texture set.
use super::{Manifest, Plan};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AssetKey {
    pub game_build: String,
    pub data_version: String,
    pub data_format: u32,
    pub inputs: Vec<String>,
}

impl Manifest {
    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn package_files(&self) -> impl Iterator<Item = (&str, &str)> {
        self.components
            .iter()
            .flat_map(|c| c.install.iter().map(|m| (c.id.as_str(), m.to.as_str())))
    }
}

impl Plan {
    /// Persist the resolved choices, including prerequisites, but never the
    /// location of a one-time local input or the transient "existing" selector.
    pub fn selections(&self) -> Vec<String> {
        let mut selected = vec![];
        for c in &self.manifest.components {
            selected.push(c.id.clone());
            for f in &c.features {
                let key = format!("{}/{}", c.id, f.id);
                selected.push(key.clone());
                for input in f.inputs.iter().filter(|input| input.optional) {
                    selected.push(format!("{key}/{}", input.id));
                }
            }
        }
        selected
    }

    pub fn asset_keys(&self) -> BTreeMap<String, AssetKey> {
        let mut out = BTreeMap::new();
        for c in &self.manifest.components {
            for f in &c.features {
                out.insert(
                    format!("{}/{}", c.id, f.id),
                    AssetKey {
                        game_build: self.manifest.game_build.clone(),
                        data_version: f.data_version.clone(),
                        data_format: f.data_format,
                        inputs: f.inputs.iter().map(|input| input.sha256.clone()).collect(),
                    },
                );
            }
        }
        out
    }

    /// Only for display after the installer has verified the selected assets.
    /// The original plan is resolved again for preview and publication.
    pub fn show_reuse(&mut self, reused: &[String]) {
        let mut needed = std::collections::BTreeSet::new();
        self.requires_tool_approval = false;
        for c in &mut self.manifest.components {
            for f in &mut c.features {
                if reused.iter().any(|id| id == &format!("{}/{}", c.id, f.id)) {
                    self.estimated_output_bytes -= f.estimated_output_bytes;
                    f.prepare.clear();
                    f.inputs.clear();
                } else {
                    needed.extend(f.inputs.iter().map(|i| &i.sha256));
                    self.requires_tool_approval |= !f.prepare.is_empty();
                }
            }
        }
        self.downloads.retain(|d| needed.contains(&d.sha256));
        self.download_bytes = self.downloads.iter().map(|d| d.bytes).sum();
    }
}

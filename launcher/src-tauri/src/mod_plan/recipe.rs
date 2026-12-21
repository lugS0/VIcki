//! Read-only views of a validated manifest. The installer authenticates the
//! full recipe before reading the smaller, selection-dependent plan.

use super::{Manifest, Plan, Step};
use anyhow::Result;

impl Manifest {
    pub fn package_digest(&self) -> &str {
        &self.package.sha256
    }

    /// Signed releases may change build metadata and the tool binary. Every
    /// other field, including all arguments, inputs and paths, must still match.
    pub fn matches_recipe(&self, mut reference: Manifest, allow_rebuild: bool) -> Result<bool> {
        if allow_rebuild {
            reference.version.clone_from(&self.version);
            reference.package.sha256.clone_from(&self.package.sha256);
            let tools = self
                .components
                .iter()
                .flat_map(|c| &c.features)
                .flat_map(|f| &f.prepare);
            let expected = reference
                .components
                .iter_mut()
                .flat_map(|c| &mut c.features)
                .flat_map(|f| &mut f.prepare);
            for (actual, known) in tools.zip(expected) {
                if let (Step::PackageTool { sha256, .. }, Step::PackageTool { sha256: pin, .. }) =
                    (actual, known)
                {
                    pin.clone_from(sha256);
                }
            }
        }
        Ok(serde_json::to_vec(self)? == serde_json::to_vec(&reference)?)
    }
}

impl Plan {
    pub fn files(&self) -> impl Iterator<Item = (&str, &str)> {
        self.manifest
            .components
            .iter()
            .flat_map(|c| &c.install)
            .map(|file| (file.from.as_str(), file.to.as_str()))
    }

    pub fn destinations(&self) -> Vec<String> {
        let mut paths: Vec<_> = self.files().map(|(_, to)| to.to_owned()).collect();
        for feature in self.manifest.components.iter().flat_map(|c| &c.features) {
            let out = &feature.install;
            paths.extend(
                out.files
                    .iter()
                    .chain(&out.directories)
                    .map(|path| format!("{}{path}", out.to)),
            );
        }
        paths
    }

    pub fn tools(&self) -> impl Iterator<Item = (&str, &str)> {
        self.manifest
            .components
            .iter()
            .flat_map(|c| &c.features)
            .flat_map(|f| &f.prepare)
            .filter_map(|step| match step {
                Step::PackageTool { path, sha256, .. } => Some((path.as_str(), sha256.as_str())),
                _ => None,
            })
    }
}

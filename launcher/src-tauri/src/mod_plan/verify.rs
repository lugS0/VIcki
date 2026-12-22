//! Local preflight for the launcher and the offline example. Callers supply the
//! bytes explicitly and no archive entry is written to disk.

use super::{Manifest, Step};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{self, Cursor, Read},
};

pub const MAX_PACKAGE_BYTES: usize = 256 * 1024 * 1024;

impl Manifest {
    /// Check consistency with this manifest. This does not authenticate a publisher.
    pub fn verify_package(&self, bytes: &[u8]) -> Result<()> {
        ensure!(
            bytes.len() <= MAX_PACKAGE_BYTES,
            "Package exceeds preview limit"
        );
        ensure!(
            format!("{:x}", Sha256::digest(bytes)) == self.package.sha256,
            "Package SHA-256 mismatch"
        );
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
        let mut wanted = BTreeMap::new();
        for c in &self.components {
            for mapping in &c.install {
                wanted.entry(mapping.from.as_str()).or_insert(None);
            }
            for step in c.features.iter().flat_map(|f| &f.prepare) {
                match step {
                    Step::PackageTool {
                        path,
                        sha256,
                        linux_path,
                        linux_sha256,
                        ..
                    } => {
                        wanted.insert(path.as_str(), Some(sha256));
                        if let (Some(path), Some(pin)) = (linux_path, linux_sha256) {
                            wanted.insert(path.as_str(), Some(pin));
                        }
                    }
                    Step::InteriorCatalog {
                        path,
                        sha256,
                        linux_path,
                        linux_sha256,
                    } => {
                        wanted.insert(path.as_str(), Some(sha256));
                        wanted.insert(linux_path.as_str(), Some(linux_sha256));
                    }
                    Step::CopyZipMember { .. } => {}
                }
            }
        }

        let mut budget = MAX_PACKAGE_BYTES as u64;
        for (path, pin) in wanted {
            let file = archive
                .by_name(path)
                .with_context(|| format!("Missing package member {path}"))?;
            ensure!(
                file.name_raw() == path.as_bytes()
                    && file.is_file()
                    && !file.is_symlink()
                    && !file.encrypted()
                    && file.size() > 0,
                "Expected a nonempty regular file at {path}"
            );
            if let Some(expected) = pin {
                let size = file.size();
                budget = budget
                    .checked_sub(size)
                    .context("Tools exceed preview limit")?;
                let mut hash = Sha256::new();
                let read = io::copy(&mut file.take(size + 1), &mut hash)?;
                ensure!(
                    read == size && &format!("{:x}", hash.finalize()) == expected,
                    "Tool SHA-256 mismatch at {path}"
                );
            }
        }
        Ok(())
    }
}

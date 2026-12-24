//! Collapse authenticated split packages into the installer's private,
//! memory-only input. No archive path is used as a filesystem destination.
use super::DownloadPlan;
use crate::mod_plan::{MAX_PACKAGE_BYTES, Manifest, Step};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read, Write},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

enum Member<'a> {
    Install,
    Tool(&'a str),
    VerifyOnly,
}

// Mirror the release builder's per-package ownership. Only the authenticated
// combined recipe can supply pins for the two native preparation tools.
fn inventory<'a>(recipe: &'a Manifest, id: &str) -> Result<BTreeMap<String, Member<'a>>> {
    let mut files = BTreeMap::new();
    let component = recipe.components.iter().find(|c| c.id == id);
    if id == "core" {
        for mapping in &component.context("Missing Core recipe")?.install {
            files.insert(mapping.from.clone(), Member::Install);
        }
        for path in ["LICENSE.txt", "README-FIRST.txt", "tools/setup_mods.py"] {
            files.insert(path.into(), Member::VerifyOnly);
        }
    } else {
        files.insert(format!("optional/vickimod_{id}.asi"), Member::Install);
        files.insert(format!("licenses/vickimod-{id}.txt"), Member::VerifyOnly);
    }
    match id {
        "coop" => {
            files.insert("tools/vickimod_coop_server.exe".into(), Member::VerifyOnly);
        }
        "vehicles" | "interiors" => {
            let step = component
                .and_then(|c| c.features.first())
                .and_then(|f| f.prepare.first())
                .context("Missing preparation recipe")?;
            let (path, pin, linux, linux_pin) = match step {
                Step::PackageTool {
                    path,
                    sha256,
                    linux_path: Some(linux),
                    linux_sha256: Some(linux_pin),
                    ..
                }
                | Step::InteriorCatalog {
                    path,
                    sha256,
                    linux_path: linux,
                    linux_sha256: linux_pin,
                } => (path, sha256, linux, linux_pin),
                _ => anyhow::bail!("Both platform tool pins are required"),
            };
            files.insert(path.clone(), Member::Tool(pin));
            files.insert(linux.clone(), Member::Tool(linux_pin));
        }
        _ => {}
    }
    Ok(files)
}

type Output = ZipWriter<Cursor<Vec<u8>>>;

fn verify_member(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
    output: &mut Output,
    role: Member<'_>,
    remaining: &mut u64,
) -> Result<String> {
    let mut file = archive
        .by_name(name)
        .with_context(|| format!("Missing {name}"))?;
    let size = file.size();
    ensure!(
        file.name_raw() == name.as_bytes()
            && size > 0
            && file.is_file()
            && !file.encrypted()
            && file
                .unix_mode()
                .is_none_or(|m| matches!(m & 0o170000, 0 | 0o100000)),
        "Invalid VIckiMOD member {name}"
    );
    *remaining = remaining
        .checked_sub(size)
        .context("Split packages exceed extraction limit")?;
    let copy = !matches!(role, Member::VerifyOnly);
    if copy {
        output.start_file(
            name,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )?;
    }
    let mut hash = Sha256::new();
    let mut buf = [0; 32 * 1024];
    let mut count = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        ensure!(count <= size, "Oversized member {name}");
        hash.update(&buf[..n]);
        if copy {
            output.write_all(&buf[..n])?;
        }
    }
    ensure!(count == size, "Truncated member {name}");
    let digest = format!("{:x}", hash.finalize());
    if let Member::Tool(pin) = role {
        ensure!(digest == pin, "Tool SHA-256 mismatch at {name}");
    }
    Ok(digest)
}

impl DownloadPlan {
    /// The caller must first bind the approved combined recipe to this index.
    pub fn assemble(
        &self,
        recipe: &Manifest,
        mut read: impl FnMut(&str, usize) -> Result<Vec<u8>>,
    ) -> Result<Vec<u8>> {
        ensure!(
            self.download_bytes <= MAX_PACKAGE_BYTES as u64,
            "Split download exceeds package limit"
        );
        let mut output = ZipWriter::new(Cursor::new(Vec::new()));
        let mut remaining = MAX_PACKAGE_BYTES as u64;
        for package in &self.downloads {
            let bytes = read(&package.file, package.bytes as usize)?;
            ensure!(
                bytes.len() as u64 == package.bytes
                    && format!("{:x}", Sha256::digest(&bytes)) == package.sha256,
                "Release size or SHA-256 mismatch for {}",
                package.file
            );
            let files = inventory(recipe, &package.id)?;
            // ZipArchive indexes by name and collapses duplicates. Check the
            // original count too. The builder emits comment-free classic ZIPs.
            let end = bytes.last_chunk::<22>().context("Missing ZIP footer")?;
            ensure!(
                &end[..4] == b"PK\x05\x06"
                    && end[20..] == [0, 0]
                    && u16::from_le_bytes([end[10], end[11]]) as usize == files.len() + 1,
                "Unexpected ZIP inventory for {}",
                package.file
            );
            let mut zip = ZipArchive::new(Cursor::new(bytes.as_slice()))?;
            ensure!(
                zip.len() == files.len() + 1 && !zip.has_overlapping_files()?,
                "Duplicate or overlapping ZIP members"
            );
            let mut sums = String::new();
            for (path, role) in files {
                let digest = verify_member(&mut zip, &path, &mut output, role, &mut remaining)?;
                sums.push_str(&format!("{digest}  {path}\n"));
            }
            let path = format!("checksums/{}.txt", package.id);
            let digest = verify_member(
                &mut zip,
                &path,
                &mut output,
                Member::VerifyOnly,
                &mut remaining,
            )?;
            ensure!(
                digest == format!("{:x}", Sha256::digest(sums.as_bytes())),
                "Invalid checksums in {}",
                package.file
            );
        }
        let bytes = output.finish()?.into_inner();
        ensure!(
            bytes.len() <= MAX_PACKAGE_BYTES,
            "Assembled package exceeds limit"
        );
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests;

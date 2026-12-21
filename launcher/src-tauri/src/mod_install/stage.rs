//! Only the launcher-approved Six Vehicles recipe reaches this boundary.
//! Unselected files, other tools and scripts are never unpacked.
use super::{Package, Preview, active, vehicles};
use crate::mods;
use anyhow::{Context, Result, ensure};
use larp_launcher::mod_plan::MAX_PACKAGE_BYTES;
use std::{
    fs::{self, File},
    io::{Cursor, Read, Seek, Write},
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

pub(super) fn member<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    from: &str,
    to: &Path,
    budget: &mut u64,
    cancel: &CancellationToken,
) -> Result<()> {
    active(cancel)?;
    let mut source = archive.by_name(from)?;
    let size = source.size();
    ensure!(
        size > 0
            && source.name_raw() == from.as_bytes()
            && source.is_file()
            && !source.is_symlink()
            && !source.encrypted(),
        "Invalid package member {from}."
    );
    *budget = budget
        .checked_sub(size)
        .context("Package extraction limit exceeded.")?;
    let parent = to.parent().context("Missing staging directory.")?;
    if !mods::check_dir(parent)? {
        fs::create_dir_all(parent)?;
    }
    ensure!(mods::check_dir(parent)?, "Missing staging directory.");
    let mut file = File::create_new(to)?;
    let mut written = 0;
    let mut buf = [0; 64 * 1024];
    loop {
        active(cancel)?;
        let n = source.read(&mut buf)?;
        if n == 0 {
            break;
        }
        written += n as u64;
        ensure!(written <= size, "Oversized package member {from}.");
        file.write_all(&buf[..n])?;
    }
    ensure!(written == size, "Incomplete package member {from}.");
    file.sync_all()?;
    Ok(())
}

pub(super) fn prepare(
    package: &Package,
    preview: &Preview,
    cache: &Path,
    work: &Path,
    cancel: &CancellationToken,
    report: &impl Fn(&'static str),
) -> Result<PathBuf> {
    let mut archive = ZipArchive::new(Cursor::new(&package.review.archive))?;
    let mut budget = MAX_PACKAGE_BYTES as u64;
    let staged = work.join("stage");
    if let (Some(tool), Some(game)) = (&preview.tool, &preview.game_dir) {
        let exe = work.join("tools/six-logos.exe");
        member(&mut archive, &tool.path, &exe, &mut budget, cancel)?;
        let output = work.join("prepared");
        vehicles::generate(
            &package.plan.downloads,
            cache,
            &exe,
            &tool.sha256,
            game,
            &output,
            cancel,
            report,
        )?;
        let data = staged.join("mods/six_mods");
        fs::create_dir_all(data.parent().unwrap())?;
        mods::rename_new(&output, &data)?;
    }
    for (from, to) in package.plan.files() {
        member(&mut archive, from, &staged.join(to), &mut budget, cancel)?;
    }
    Ok(staged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn only_named_files_are_staged_with_a_shared_limit_and_no_replacement() -> Result<()> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for name in ["selected.asi", "other.asi"] {
            writer.start_file(name, SimpleFileOptions::default())?;
            writer.write_all(b"file")?;
        }
        let mut zip = ZipArchive::new(writer.finish()?)?;
        let stage = tempfile::tempdir()?;
        let first = stage.path().join("mods/first.asi");
        let second = stage.path().join("mods/other.asi");
        let mut budget = 7;
        let cancel = CancellationToken::new();
        member(&mut zip, "selected.asi", &first, &mut budget, &cancel)?;
        assert_eq!(budget, 3);
        assert!(!second.exists());
        assert!(member(&mut zip, "other.asi", &second, &mut budget, &cancel).is_err());
        budget = 8;
        fs::write(&first, b"keep")?;
        assert!(member(&mut zip, "other.asi", &first, &mut budget, &cancel).is_err());
        assert_eq!(fs::read(&first)?, b"keep");
        cancel.cancel();
        assert!(member(&mut zip, "other.asi", &second, &mut budget, &cancel).is_err());
        assert!(!second.exists());
        Ok(())
    }
}

//! Only launcher-approved Six Mods recipes reach this boundary.
//! Unselected files, other tools and scripts are never unpacked.
use super::{Package, Preview, active, interiors, vehicles};
use crate::mods;
use anyhow::{Context, Result, ensure};
use larp_launcher::mod_plan::MAX_PACKAGE_BYTES;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Cursor, Read, Seek, Write},
    path::{Path, PathBuf},
    process::Command,
};
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

pub(super) fn digest(mut file: File, cancel: &CancellationToken) -> Result<String> {
    let mut hash = Sha256::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        active(cancel)?;
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

// Hold the verified handle until the worker exits. On Windows it denies write
// and delete sharing. Linux executes the same open file even after a rename.
pub(super) fn verified_tool(
    exe: &Path,
    pin: &str,
    cancel: &CancellationToken,
) -> Result<(File, Command)> {
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };
        let file = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(exe)?;
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "Expected a regular tool file."
        );
        file
    };
    #[cfg(target_os = "linux")]
    let file = crate::mod_dependencies::regular_file(exe)?;
    ensure!(
        digest(file.try_clone()?, cancel)? == pin,
        "The staged tool changed."
    );
    #[cfg(windows)]
    let command = Command::new(exe);
    #[cfg(target_os = "linux")]
    let command = {
        use std::os::{
            fd::AsRawFd,
            unix::fs::{MetadataExt, PermissionsExt},
        };
        ensure!(
            file.metadata()?.nlink() == 1,
            "Unexpected hard-linked tool."
        );
        file.set_permissions(fs::Permissions::from_mode(0o500))?;
        Command::new(format!("/proc/self/fd/{}", file.as_raw_fd()))
    };
    Ok((file, command))
}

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

pub(super) struct Staged {
    pub root: PathBuf,
    pub generated: BTreeMap<String, String>,
}

pub(super) fn prepare(
    package: &Package,
    preview: &Preview,
    cache: &Path,
    work: &Path,
    cancel: &CancellationToken,
    report: &impl Fn(&'static str),
) -> Result<Staged> {
    let mut generated = BTreeMap::new();
    let mut archive = ZipArchive::new(Cursor::new(&package.review.archive))?;
    let mut budget = MAX_PACKAGE_BYTES as u64;
    let staged = work.join("stage");
    if let (Some(tool), Some(game)) = (&preview.tool, &preview.game_dir) {
        ensure!(
            package.plan.tools_supported(),
            "Unsupported vehicle importer."
        );
        let exe = work.join(&tool.path);
        member(&mut archive, &tool.path, &exe, &mut budget, cancel)?;
        let output = work.join("prepared");
        let inventory = vehicles::generate(
            &package.plan.downloads,
            cache,
            &exe,
            &tool.sha256,
            game,
            &output,
            cancel,
            report,
        )?;
        for (path, sha) in inventory {
            generated.insert(format!("mods/six_mods/{path}"), sha);
        }
        let data = staged.join("mods/six_mods");
        fs::create_dir_all(data.parent().unwrap())?;
        mods::rename_new(&output, &data)?;
    }
    if let Some(catalog) = &preview.catalog {
        let dest = staged.join(super::managed::CATALOG);
        let bytes = if let Some((name, pin)) = package.plan.catalog_generator() {
            let root = work.join("interiors");
            fs::create_dir(&root)?;
            let exe = root.join(name);
            member(&mut archive, name, &exe, &mut budget, cancel)?;
            interiors::generate(
                &exe,
                pin,
                &root,
                preview
                    .game_dir
                    .as_deref()
                    .context("Missing game folder.")?,
                cancel,
                report,
            )?
        } else {
            catalog.read_existing()?
        };
        active(cancel)?;
        fs::create_dir_all(dest.parent().unwrap())?;
        let mut file = File::create_new(dest)?;
        generated.insert(
            super::managed::CATALOG.to_owned(),
            format!("{:x}", Sha256::digest(&bytes)),
        );
        file.write_all(&bytes)?;
        file.sync_all()?;
    }
    for (from, to) in package.plan.files() {
        member(&mut archive, from, &staged.join(to), &mut budget, cancel)?;
    }
    Ok(Staged {
        root: staged,
        generated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn staged_tool_must_still_match_its_approved_digest() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("tool");
        let cancel = CancellationToken::new();
        let pin = format!("{:x}", Sha256::digest(b"reviewed"));
        fs::write(&path, b"changed")?;
        assert!(verified_tool(&path, &pin, &cancel).is_err());
        fs::write(&path, b"reviewed")?;
        let (_lock, _command) = verified_tool(&path, &pin, &cancel)?;
        #[cfg(windows)]
        assert!(fs::remove_file(&path).is_err());
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_executes_the_checked_descriptor_with_owner_permissions() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("tool");
        let cancel = CancellationToken::new();
        let bytes = fs::read("/bin/true")?;
        let pin = format!("{:x}", Sha256::digest(&bytes));
        fs::write(&path, bytes)?;
        let (_lock, mut command) = verified_tool(&path, &pin, &cancel)?;
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o500);
        fs::rename(&path, dir.path().join("moved"))?;
        fs::write(&path, b"changed")?;
        assert!(crate::tests_contract::start_fixture(|| command.status()).success());
        Ok(())
    }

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

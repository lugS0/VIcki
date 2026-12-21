//! Additive commit for a private, verified staging tree on the runtime volume.
//! Reused files are never moved. Publish the one generated directory last, so
//! recovery never has to delete a directory full of potentially changed files.

use super::active;
use crate::{mod_dependencies::regular_file, mods};
use anyhow::{Context, Result, bail, ensure};
use larp_launcher::safe_name;
use same_file::Handle;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

fn parked(name: &str) -> Option<&str> {
    name.rsplit_once('.').and_then(|(base, ext)| {
        (ext.eq_ignore_ascii_case("disabled") || ext.eq_ignore_ascii_case("off")).then_some(base)
    })
}

fn validate(paths: &[String]) -> Result<()> {
    ensure!(!paths.is_empty(), "Nothing to install.");
    let mut names = BTreeMap::new();
    let mut directory = false;
    for item in paths {
        let name = item.strip_suffix('/').unwrap_or(item);
        if item != name {
            ensure!(!directory, "Only one generated directory can be committed.");
            directory = true;
        }
        ensure!(
            name.starts_with("mods/")
                && name.split('/').all(|part| part.is_ascii()
                    && safe_name(part)
                    && !part.starts_with(['.', ' '])
                    && parked(part).is_none()),
            "Invalid mod destination."
        );
        // Check case aliases in the plan even when none of its parents exist yet.
        for (i, _) in name.match_indices('/') {
            let parent = &name[..i];
            let claim = names
                .entry(parent.to_ascii_lowercase())
                .or_insert(Some(parent));
            ensure!(*claim == Some(parent), "Conflicting mod destination.");
        }
        ensure!(
            names.insert(name.to_ascii_lowercase(), None).is_none(),
            "Conflicting mod destination."
        );
    }
    Ok(())
}

fn single_file(path: &Path) -> Result<File> {
    let file = regular_file(path)?;
    #[cfg(windows)]
    let links = {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{
            Foundation::HANDLE,
            Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle},
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: file remains open and info is writable throughout the call.
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info)? };
        info.nNumberOfLinks
    };
    #[cfg(target_os = "linux")]
    let links = {
        use std::os::unix::fs::MetadataExt;
        file.metadata()?.nlink()
    };
    ensure!(links == 1, "Hard-linked mod files cannot be managed.");
    Ok(file)
}

// Hold the parent across namespace changes. Windows denies renames of the
// directory while our handle is open. Linux mutations are descriptor-relative.
fn pin_parent(path: &Path) -> Result<File> {
    let dir = path.parent().context("Missing mod parent.")?;
    ensure!(mods::check_dir(dir)?, "Mod parent disappeared.");
    #[cfg(windows)]
    {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        let handle = File::options()
            .read(true)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
            .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
            .open(dir)?;
        let meta = handle.metadata()?;
        ensure!(
            meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "Invalid mod parent."
        );
        Ok(handle)
    }
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
        Ok(openat2(
            CWD,
            dir,
            OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::NO_SYMLINKS,
        )?
        .into())
    }
}

fn move_new(
    from: &Path,
    to: &Path,
    original: Option<&Handle>,
    cancel: &CancellationToken,
) -> Result<()> {
    let _source = pin_parent(from)?;
    let _destination = pin_parent(to)?;
    ensure!(mods::metadata(from)?.is_some(), "Mod input disappeared.");
    if let Some(original) = original {
        ensure!(
            &Handle::from_file(single_file(from)?)? == original,
            "Mod input changed."
        );
    }
    active(cancel)?;
    #[cfg(windows)]
    mods::rename_new(from, to)?;
    #[cfg(target_os = "linux")]
    rustix::fs::renameat_with(
        &_source,
        from.file_name().unwrap(),
        &_destination,
        to.file_name().unwrap(),
        rustix::fs::RenameFlags::NOREPLACE,
    )?;
    Ok(())
}

// Reject ambiguous names on both hosts, including disabled copies and Windows
// short-name aliases. Only create missing parents during the commit itself.
fn destination(
    runtime: &Path,
    item: &str,
    mut created: Option<&mut Vec<(PathBuf, Handle)>>,
) -> Result<Option<File>> {
    let mut dir = runtime.to_owned();
    let mut parts = item.trim_end_matches('/').split('/').peekable();
    while let Some(part) = parts.next() {
        ensure!(mods::check_dir(&dir)?, "Mod folder disappeared.");
        let mut exact = false;
        for entry in fs::read_dir(&dir)? {
            let Ok(name) = entry?.file_name().into_string() else {
                continue;
            };
            if name.eq_ignore_ascii_case(part) {
                ensure!(name == part, "Conflicting capitalization in {item}.");
                exact = true;
            }
            ensure!(
                !parked(&name).is_some_and(|base| base.eq_ignore_ascii_case(part)),
                "A disabled copy of {part} already exists."
            );
        }
        dir.push(part);
        let meta = mods::metadata(&dir)?;
        ensure!(
            meta.is_some() == exact,
            "Ambiguous or changing path at {item}."
        );
        if parts.peek().is_none() {
            ensure!(
                !item.ends_with('/') || !exact,
                "Generated data already exists at {item}."
            );
            return exact.then(|| single_file(&dir)).transpose();
        }
        if let Some(meta) = meta {
            ensure!(meta.is_dir(), "A file blocks the destination {item}.");
        } else if let Some(journal) = created.as_mut() {
            let _parent = pin_parent(&dir)?;
            #[cfg(windows)]
            fs::create_dir(&dir)?;
            #[cfg(target_os = "linux")]
            rustix::fs::mkdirat(&_parent, dir.file_name().unwrap(), rustix::fs::Mode::RWXU)?;
            journal.push((dir.clone(), Handle::from_path(&dir)?));
        } else {
            return Ok(None);
        }
    }
    bail!("Invalid mod destination.")
}

pub(super) fn preflight(runtime: &Path, paths: &[String]) -> Result<()> {
    validate(paths)?;
    for path in paths {
        destination(runtime, path, None)?;
    }
    Ok(())
}

fn fingerprint(mut file: &File, cancel: &CancellationToken) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut buf = [0; 64 * 1024];
    loop {
        active(cancel)?;
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&buf[..n]);
    }
}

struct Addition {
    path: PathBuf,
    original: Handle,
    hash: [u8; 32],
}

impl Addition {
    fn unchanged(&self, path: &Path) -> Result<bool> {
        let current = Handle::from_file(single_file(path)?)?;
        Ok(current == self.original
            && fingerprint(current.as_file(), &CancellationToken::new())? == self.hash)
    }

    fn undo(self, runtime: &Path) -> Result<()> {
        ensure!(
            self.unchanged(&self.path)?,
            "Installed file was changed. It was kept."
        );
        // A concurrent replacement can race even a fresh identity check. Move
        // without overwrite, then recheck in a private location outside the
        // auto-cleaned staging tree. Never auto-delete a displaced replacement.
        let private = tempfile::Builder::new()
            .prefix(".mod-recovery-")
            .tempdir_in(runtime)?
            .keep();
        let displaced = private.join("item");
        let result = (|| {
            let retry = CancellationToken::new();
            move_new(&self.path, &displaced, Some(&self.original), &retry)?;
            if !self.unchanged(&displaced).unwrap_or(false) {
                move_new(&displaced, &self.path, None, &retry)?;
                bail!("Concurrent replacement kept.");
            }
            fs::remove_file(&displaced)?;
            Ok(())
        })();
        let _ = fs::remove_dir(&private);
        result.with_context(|| format!("Recovery interrupted. Check {}.", private.display()))
    }
}

#[derive(Default)]
struct Journal {
    added: Vec<Addition>,
    created: Vec<(PathBuf, Handle)>,
}

impl Journal {
    fn rollback(self, runtime: &Path) -> Result<()> {
        let mut failure = None;
        for entry in self.added.into_iter().rev() {
            if let Err(e) = entry.undo(runtime) {
                failure.get_or_insert(e);
            }
        }
        for (dir, identity) in self.created.into_iter().rev() {
            if mods::check_dir(&dir).unwrap_or(false)
                && Handle::from_path(&dir).is_ok_and(|current| current == identity)
            {
                // Never recursively remove a shared directory.
                drop(identity);
                let _ = fs::remove_dir(dir);
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

fn check_tree(path: &Path, cancel: &CancellationToken) -> Result<()> {
    ensure!(mods::check_dir(path)?, "Missing generated mod directory.");
    let mut names = BTreeSet::new();
    // The approved vehicle-assets recipe emits a flat set of regular files.
    for entry in fs::read_dir(path)? {
        active(cancel)?;
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("Invalid asset name."))?;
        ensure!(
            name.is_ascii() && names.insert(name.to_ascii_lowercase()),
            "Ambiguous asset name."
        );
        single_file(&entry.path())?;
    }
    ensure!(!names.is_empty(), "Empty generated mod directory.");
    Ok(())
}

pub(super) fn commit(
    runtime: &Path,
    staged: &Path,
    paths: &[String],
    cancel: &CancellationToken,
) -> Result<(usize, usize)> {
    apply(runtime, staged, paths, cancel, |_| Ok(()))
}

fn apply(
    runtime: &Path,
    staged: &Path,
    paths: &[String],
    cancel: &CancellationToken,
    mut after_add: impl FnMut(&Path) -> Result<()>,
) -> Result<(usize, usize)> {
    active(cancel)?;
    preflight(runtime, paths)?;
    ensure!(
        staged
            .strip_prefix(runtime)
            .ok()
            .and_then(|p| p.iter().next())
            .is_some_and(|name| !name.eq_ignore_ascii_case("mods"))
            && mods::check_dir(staged)?,
        "Invalid mod staging folder."
    );
    let mut ordered: Vec<_> = paths.iter().collect();
    ordered.sort_by_key(|path| {
        let name = path.to_ascii_lowercase();
        (
            name.ends_with('/'),
            name.ends_with(".asi") || name.ends_with(".dll"),
        )
    });
    let mut journal = Journal::default();
    let mut reused = 0;
    let result = (|| {
        for item in ordered {
            active(cancel)?;
            let relative = item.trim_end_matches('/');
            let from = staged.join(relative);
            let to = runtime.join(relative);
            if item.ends_with('/') {
                check_tree(&from, cancel)?;
                destination(runtime, item, Some(&mut journal.created))?;
                // Final operation. Either the complete tree becomes visible, or
                // the caller retains it in staging and we undo the file moves.
                move_new(&from, &to, None, cancel)?;
                return Ok((journal.added.len() + 1, reused));
            }
            let source = single_file(&from)?;
            let hash = fingerprint(&source, cancel)?;
            let existing = destination(runtime, item, Some(&mut journal.created))?;
            if let Some(existing) = existing {
                ensure!(
                    existing.metadata()?.len() == source.metadata()?.len()
                        && fingerprint(&existing, cancel)? == hash,
                    "Existing {item} differs. The current installation was kept."
                );
                reused += 1;
                continue;
            }
            let entry = Addition {
                path: to,
                original: Handle::from_file(source)?,
                hash,
            };
            move_new(&from, &entry.path, Some(&entry.original), cancel)?;
            journal.added.push(entry);
            after_add(&runtime.join(relative))?;
        }
        active(cancel)?;
        Ok((journal.added.len(), reused))
    })();
    match result {
        Ok(counts) => Ok(counts),
        Err(error) => {
            journal
                .rollback(runtime)
                .with_context(|| format!("{error} Rollback was incomplete."))?;
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests;

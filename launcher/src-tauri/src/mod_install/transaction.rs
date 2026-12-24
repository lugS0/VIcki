//! Reconcile the reviewed file inventory against a private staging tree on the
//! runtime volume. Only the receipt owner supplies paths and expected hashes.
//! Never move a reused file or recursively delete a user's directory.

mod journal;

use super::{active, stage};
use crate::{mod_dependencies::regular_file, mods};
use anyhow::{Context, Result, bail, ensure};
use journal::Journal;
use larp_launcher::safe_name;
use same_file::Handle;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

pub(super) const RECEIPT: &str = "vickimod-install.json";

pub(super) struct Change {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

fn parked(name: &str) -> Option<&str> {
    name.rsplit_once('.').and_then(|(base, ext)| {
        (ext.eq_ignore_ascii_case("disabled") || ext.eq_ignore_ascii_case("off")).then_some(base)
    })
}

fn validate_path(item: &str) -> Result<()> {
    if item == RECEIPT {
        return Ok(());
    }
    let relative = item
        .strip_prefix("mods/")
        .context("Invalid mod destination.")?;
    for part in relative.split('/') {
        ensure!(
            part.is_ascii() && safe_name(part) && !part.starts_with(['.', ' ']),
            "Invalid mod destination."
        );
        if let Some(name) = parked(part) {
            ensure!(
                relative == part && (name.ends_with(".asi") || name.ends_with(".dll")),
                "Invalid disabled mod destination."
            );
        }
    }
    Ok(())
}

fn validate(changes: &[Change]) -> Result<()> {
    ensure!(!changes.is_empty(), "Nothing to install.");
    let mut names = BTreeMap::new();
    for (index, change) in changes.iter().enumerate() {
        let item = change.path.as_str();
        validate_path(item)?;
        ensure!(
            item != RECEIPT || index + 1 == changes.len(),
            "The installation record must be last."
        );
        for digest in change.before.iter().chain(&change.after) {
            ensure!(
                digest.len() == 64
                    && digest
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
                "Invalid mod file digest."
            );
        }
        let name = parked(item).unwrap_or(item);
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

fn move_new(from: &Path, to: &Path, original: &Handle, cancel: &CancellationToken) -> Result<()> {
    let _source = pin_parent(from)?;
    let _destination = pin_parent(to)?;
    ensure!(mods::metadata(from)?.is_some(), "Mod input disappeared.");
    ensure!(
        &Handle::from_file(single_file(from)?)? == original,
        "Mod input changed."
    );
    // A user can park a plugin while staging or rolling back a replacement.
    // Never restore the active name alongside that parked copy.
    let dir = to.parent().context("Missing mod parent.")?;
    if dir.ends_with("mods") {
        let name = to
            .file_name()
            .and_then(|s| s.to_str())
            .context("Invalid plugin name.")?;
        ensure!(
            !Inspector::default().exact(dir, name, name)?,
            "A copy of {name} already exists."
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

// An active plugin and its parked variants share a single slot. Any extra
// variant or different spelling makes that slot unsafe to inspect or change.
fn slot(mut name: &str) -> &str {
    while let Some(base) = parked(name) {
        name = base;
    }
    name
}

type Names = BTreeMap<String, Option<String>>;

/// Scope this to one read pass. The vehicle inventory uses over a thousand
/// distinct names in one flat directory. Index that directory once per pass,
/// but always check current metadata, link count and contents for each file.
#[derive(Default)]
pub(super) struct Inspector {
    assets: Option<(PathBuf, Names)>,
}

impl Inspector {
    fn exact(&mut self, dir: &Path, part: &str, item: &str) -> Result<bool> {
        let key = slot(part);
        if dir.ends_with("mods/vickimod/vehicle-assets") {
            if self.assets.as_ref().is_none_or(|(path, _)| path != dir) {
                let mut names = Names::new();
                for entry in fs::read_dir(dir)? {
                    if let Ok(name) = entry?.file_name().into_string() {
                        names
                            .entry(slot(&name).to_ascii_lowercase())
                            .and_modify(|seen| *seen = None)
                            .or_insert(Some(name));
                    }
                }
                self.assets = Some((dir.to_owned(), names));
            }
            let names = &self.assets.as_ref().unwrap().1;
            let Some(name) = names.get(&key.to_ascii_lowercase()) else {
                return Ok(false);
            };
            ensure!(name.as_deref() == Some(part), "Conflicting name in {item}.");
            return Ok(true);
        }
        let mut exact = false;
        for entry in fs::read_dir(dir)? {
            let Ok(name) = entry?.file_name().into_string() else {
                continue;
            };
            if slot(&name).eq_ignore_ascii_case(key) {
                ensure!(name == part, "Conflicting or disabled copy of {part}.");
                exact = true;
            }
        }
        Ok(exact)
    }

    // Reject ambiguous names on both hosts, including Windows short-name
    // aliases. Create missing parents only for a new file during commit.
    fn destination(
        &mut self,
        runtime: &Path,
        item: &str,
        mut created: Option<&mut Vec<(PathBuf, Handle)>>,
    ) -> Result<Option<File>> {
        let mut dir = runtime.to_owned();
        let mut parts = item.split('/').peekable();
        while let Some(part) = parts.next() {
            ensure!(mods::check_dir(&dir)?, "Mod folder disappeared.");
            let exact = self.exact(&dir, part, item)?;
            dir.push(part);
            let meta = mods::metadata(&dir)?;
            ensure!(
                meta.is_some() == exact,
                "Ambiguous or changing path at {item}."
            );
            if parts.peek().is_none() {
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

    pub(super) fn inspect(
        &mut self,
        runtime: &Path,
        path: &str,
        cancel: &CancellationToken,
    ) -> Result<Option<String>> {
        active(cancel)?;
        validate_path(path)?;
        self.destination(runtime, path, None)?
            .map(|file| stage::digest(file, cancel))
            .transpose()
    }
}

pub(super) fn inspect(
    runtime: &Path,
    path: &str,
    cancel: &CancellationToken,
) -> Result<Option<String>> {
    Inspector::default().inspect(runtime, path, cancel)
}

pub(super) fn reconcile(
    runtime: &Path,
    staged: &Path,
    changes: &[Change],
    cancel: &CancellationToken,
) -> Result<()> {
    apply(runtime, staged, changes, cancel, |_| Ok(()))
}

fn apply(
    runtime: &Path,
    staged: &Path,
    changes: &[Change],
    cancel: &CancellationToken,
    mut after_change: impl FnMut(&Path) -> Result<()>,
) -> Result<()> {
    active(cancel)?;
    validate(changes)?;
    ensure!(
        staged
            .strip_prefix(runtime)
            .ok()
            .and_then(|p| p.iter().next())
            .is_some_and(|name| !name.eq_ignore_ascii_case("mods"))
            && mods::check_dir(staged)?,
        "Invalid mod staging folder."
    );
    let mut existing = Inspector::default();
    let mut sources = Inspector::default();
    let mut journal = Journal::new(runtime)?;
    let result = (|| {
        for change in changes {
            active(cancel)?;
            let Change {
                path,
                before,
                after,
            } = change;
            let create = before.is_none() && after.is_some();
            let current =
                existing.destination(runtime, path, create.then_some(&mut journal.created))?;
            ensure!(
                current.is_some() == before.is_some(),
                "Existing {path} changed. Review the installation again."
            );
            if before == after {
                if let Some(file) = current {
                    ensure!(
                        Some(stage::digest(file, cancel)?) == *before,
                        "Existing {path} differs."
                    );
                }
                continue;
            }
            let from = staged.join(path);
            let to = runtime.join(path);
            let source = if let Some(hash) = after {
                let file = sources
                    .destination(staged, path, None)?
                    .context("Missing staged file.")?;
                Some((checked(file, path, hash, cancel)?, hash))
            } else {
                None
            };
            if let (Some(file), Some(hash)) = (current, before) {
                journal.remove(&to, checked(file, path, hash, cancel)?, hash, cancel)?;
            }
            if let Some((file, hash)) = source {
                journal.add(&from, &to, file, hash, cancel)?;
            }
            after_change(&to)?;
        }
        // A long asset import may outlive a change to a plugin's enabled
        // state. Recheck those small executable files before finalizing.
        for change in changes {
            let name = slot(&change.path);
            if name.ends_with(".asi") || name.ends_with(".dll") {
                ensure!(
                    inspect(runtime, &change.path, cancel)? == change.after,
                    "Plugin changed during installation."
                );
            }
        }
        active(cancel)
    })();
    match result {
        Ok(()) => journal.finish(),
        Err(error) => {
            journal
                .rollback()
                .with_context(|| format!("{error} Rollback was incomplete."))?;
            Err(error)
        }
    }
}

fn checked(file: File, path: &str, hash: &str, cancel: &CancellationToken) -> Result<Handle> {
    ensure!(
        stage::digest(file.try_clone()?, cancel)? == hash,
        "File {path} differs from the reviewed copy."
    );
    Ok(Handle::from_file(file)?)
}

#[cfg(test)]
mod tests;

//! Record every successful rename immediately. Recovery lives outside the
//! automatically cleaned workspace so even an interrupted rollback keeps the
//! displaced files. Never recursively remove a recovery directory.

use super::{Handle, move_new, single_file, stage};
use crate::mods;
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

// A full vehicle update can involve over two thousand renames. Avoid holding
// an fd per file on Linux filesystems with stable birth times.
#[derive(PartialEq, Eq)]
enum Identity {
    Open(Handle),
    #[cfg(target_os = "linux")]
    Inode(u64, u64, std::time::SystemTime),
}

impl From<Handle> for Identity {
    fn from(file: Handle) -> Self {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::MetadataExt;
            if let Ok(meta) = file.as_file().metadata()
                && let Ok(birth) = meta.created()
            {
                return Self::Inode(meta.dev(), meta.ino(), birth);
            }
        }
        Self::Open(file)
    }
}

struct Entry {
    live: PathBuf,
    backup: Option<PathBuf>,
    id: Identity,
    hash: String,
}

impl Entry {
    fn check_id(&self, path: &Path) -> Result<()> {
        ensure!(
            self.id == Identity::from(Handle::from_file(single_file(path)?)?),
            "Mod file replaced during installation."
        );
        Ok(())
    }

    fn unchanged(&self, path: &Path, retry: &CancellationToken) -> Result<Handle> {
        let file = single_file(path)?;
        ensure!(
            self.id == Identity::from(Handle::from_file(file.try_clone()?)?)
                && stage::digest(file.try_clone()?, retry)? == self.hash,
            "Mod file changed during installation. It was kept."
        );
        Ok(Handle::from_file(file)?)
    }

    fn undo(&self, recovery: &Path, index: usize) -> Result<()> {
        let retry = CancellationToken::new();
        if let Some(backup) = &self.backup {
            let original = self.unchanged(backup, &retry)?;
            return move_new(backup, &self.live, &original, &retry);
        }
        // A concurrent replacement can race even a fresh identity check.
        // Move without overwrite and recheck in the private directory.
        let original = self.unchanged(&self.live, &retry)?;
        let displaced = recovery.join(format!("added-{index}"));
        move_new(&self.live, &displaced, &original, &retry)?;
        if self.unchanged(&displaced, &retry).is_err() {
            let other = Handle::from_file(single_file(&displaced)?)?;
            move_new(&displaced, &self.live, &other, &retry)?;
            bail!("Concurrent replacement kept.");
        }
        fs::remove_file(displaced)?;
        Ok(())
    }
}

pub(super) struct Journal {
    recovery: PathBuf,
    entries: Vec<Entry>,
    pub(super) created: Vec<(PathBuf, Handle)>,
}

impl Journal {
    pub(super) fn new(runtime: &Path) -> Result<Self> {
        let recovery = tempfile::Builder::new()
            .prefix(".mod-recovery-")
            .tempdir_in(runtime)?
            .keep();
        Ok(Self {
            recovery,
            entries: Vec::new(),
            created: Vec::new(),
        })
    }

    pub(super) fn add(
        &mut self,
        staged: &Path,
        live: &Path,
        file: Handle,
        hash: &str,
        cancel: &CancellationToken,
    ) -> Result<()> {
        move_new(staged, live, &file, cancel)?;
        self.entries.push(Entry {
            live: live.to_owned(),
            backup: None,
            id: file.into(),
            hash: hash.to_owned(),
        });
        self.entries.last().unwrap().check_id(live)
    }

    pub(super) fn remove(
        &mut self,
        live: &Path,
        file: Handle,
        hash: &str,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let backup = self
            .recovery
            .join(format!("original-{}", self.entries.len()));
        move_new(live, &backup, &file, cancel)?;
        self.entries.push(Entry {
            live: live.to_owned(),
            backup: Some(backup.clone()),
            id: file.into(),
            hash: hash.to_owned(),
        });
        self.entries.last().unwrap().check_id(&backup)
    }

    pub(super) fn rollback(self) -> Result<()> {
        let mut failure = None;
        for (index, entry) in self.entries.into_iter().enumerate().rev() {
            if let Err(e) = entry.undo(&self.recovery, index) {
                failure.get_or_insert(e);
            }
        }
        for (dir, identity) in self.created.into_iter().rev() {
            if mods::check_dir(&dir).unwrap_or(false)
                && Handle::from_path(&dir).is_ok_and(|current| current == identity)
            {
                drop(identity);
                let _ = fs::remove_dir(dir);
            }
        }
        let _ = fs::remove_dir(&self.recovery);
        failure
            .map_or(Ok(()), Err)
            .with_context(|| format!("Recovery interrupted. Check {}.", self.recovery.display()))
    }

    pub(super) fn finish(self) -> Result<()> {
        // The receipt has committed. Never undo a completed installation on
        // a cleanup error, nor delete a backup modified via another handle.
        let cleanup = || -> Result<()> {
            let retry = CancellationToken::new();
            for entry in self.entries {
                if let Some(backup) = &entry.backup {
                    entry.unchanged(backup, &retry)?;
                    fs::remove_file(backup)?;
                }
            }
            fs::remove_dir(&self.recovery)?;
            Ok(())
        };
        cleanup().with_context(|| {
            format!(
                "Mod changes applied. Check remaining backups in {}.",
                self.recovery.display()
            )
        })
    }
}

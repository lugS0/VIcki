use super::*;
use sha2::{Digest, Sha256};

const CORE: &str = "mods/vickimod_core.dll";
const VEHICLES: &str = "mods/vickimod_vehicles.asi";
const DATA: &str = "mods/vickimod/catalog/data.json";
const ASSET: &str = "mods/vickimod/vehicle-assets/catalog.json";

fn put(root: &Path, name: &str, bytes: &[u8]) {
    let file = root.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, bytes).unwrap();
}

fn hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn change(path: &str, before: Option<&str>, after: Option<&str>) -> Change {
    Change {
        path: path.into(),
        before: before.map(hash),
        after: after.map(hash),
    }
}

fn fixture() -> (tempfile::TempDir, PathBuf, Vec<Change>) {
    let runtime = tempfile::tempdir().unwrap();
    let staged = runtime.path().join("work/unpacked");
    let mut changes = Vec::new();
    for (path, bytes) in [
        (DATA, "catalog"),
        (CORE, "core"),
        (VEHICLES, "vehicles"),
        (ASSET, "assets"),
        (RECEIPT, "record"),
    ] {
        put(&staged, path, bytes.as_bytes());
        changes.push(change(path, None, Some(bytes)));
    }
    (runtime, staged, changes)
}

fn recovered(root: &Path) -> Vec<PathBuf> {
    fs::read_dir(root)
        .unwrap()
        .filter_map(|entry| {
            let entry = entry.unwrap();
            entry
                .file_name()
                .to_str()
                .unwrap()
                .starts_with(".mod-recovery-")
                .then(|| entry.path())
        })
        .collect()
}

#[test]
fn updates_reuses_removes_and_publishes_the_record_last() {
    let (runtime, staged, mut changes) = fixture();
    let root = runtime.path();
    put(root, CORE, b"core");
    put(root, VEHICLES, b"previous");
    put(root, RECEIPT, b"old record");
    put(root, "mods/vickimod/settings.json", b"personal");
    put(root, "mods/vickimod/vehicle-assets/old.json", b"old");
    let core = Handle::from_path(root.join(CORE)).unwrap();
    fs::remove_file(staged.join(CORE)).unwrap();
    changes[1].before = Some(hash("core"));
    changes[2].before = Some(hash("previous"));
    changes[4].before = Some(hash("old record"));
    changes.insert(
        4,
        change("mods/vickimod/vehicle-assets/old.json", Some("old"), None),
    );
    let mut order = Vec::new();
    apply(root, &staged, &changes, &CancellationToken::new(), |file| {
        order.push(file.to_owned());
        Ok(())
    })
    .unwrap();
    assert_eq!(
        order,
        [
            DATA,
            VEHICLES,
            ASSET,
            "mods/vickimod/vehicle-assets/old.json",
            RECEIPT
        ]
        .map(|path| root.join(path))
    );
    assert_eq!(core, Handle::from_path(root.join(CORE)).unwrap());
    assert_eq!(
        fs::read(root.join("mods/vickimod/settings.json")).unwrap(),
        b"personal"
    );
    assert_eq!(fs::read(root.join(ASSET)).unwrap(), b"assets");
    assert_eq!(fs::read(root.join(VEHICLES)).unwrap(), b"vehicles");
    assert_eq!(fs::read(root.join(RECEIPT)).unwrap(), b"record");
    assert!(!root.join("mods/vickimod/vehicle-assets/old.json").exists());
    assert!(recovered(root).is_empty());
}

#[test]
fn stale_destination_or_corrupted_input_undo_all_changes() {
    for target in [RECEIPT, ASSET, VEHICLES] {
        let (runtime, staged, mut changes) = fixture();
        let root = runtime.path();
        put(root, CORE, b"earlier");
        let core = Handle::from_path(root.join(CORE)).unwrap();
        changes[1].before = Some(hash("earlier"));
        match target {
            RECEIPT => put(root, target, b"mine"),
            ASSET => put(&staged, target, b"corrupt"),
            _ => {
                put(root, target, b"mine");
                changes[2].before = Some(hash("vehicles"));
            }
        }
        assert!(reconcile(root, &staged, &changes, &CancellationToken::new()).is_err());
        if target != ASSET {
            assert_eq!(fs::read(root.join(target)).unwrap(), b"mine");
        }
        assert_eq!(core, Handle::from_path(root.join(CORE)).unwrap());
        assert_eq!(fs::read(root.join(CORE)).unwrap(), b"earlier");
        assert!(!root.join("mods/vickimod").exists());
        assert!(recovered(root).is_empty());
    }
}

#[test]
fn cancellation_before_record_publication_restores_an_empty_installation() {
    let (runtime, staged, changes) = fixture();
    let root = runtime.path();
    let cancel = CancellationToken::new();
    let error = apply(root, &staged, &changes, &cancel, |file| {
        if file == root.join(ASSET) {
            cancel.cancel();
        }
        Ok(())
    })
    .unwrap_err();
    assert!(error.to_string().contains("canceled"), "{error:#}");
    assert!(!root.join("mods").exists());
    assert!(!root.join(RECEIPT).exists());
    assert!(recovered(root).is_empty());
}

#[test]
fn cancel_after_record_move_restores_removed_and_updated_files_with_record() {
    let (runtime, staged, mut changes) = fixture();
    let root = runtime.path();
    put(root, CORE, b"old");
    put(root, VEHICLES, b"vehicles");
    put(root, RECEIPT, b"previous");
    changes[1].before = Some(hash("old"));
    changes[2] = change(VEHICLES, Some("vehicles"), None);
    changes[4].before = Some(hash("previous"));
    let cancel = CancellationToken::new();
    assert!(
        apply(root, &staged, &changes, &cancel, |file| {
            if file == root.join(RECEIPT) {
                cancel.cancel();
            }
            Ok(())
        })
        .is_err()
    );
    assert_eq!(fs::read(root.join(CORE)).unwrap(), b"old");
    assert_eq!(fs::read(root.join(VEHICLES)).unwrap(), b"vehicles");
    assert_eq!(fs::read(root.join(RECEIPT)).unwrap(), b"previous");
    assert!(!root.join("mods/vickimod").exists());
    assert!(recovered(root).is_empty());
}

#[test]
fn rollback_preserves_replacements_even_with_identical_bytes_and_in_place_edits() {
    for replacement in [true, false] {
        let (runtime, staged, mut changes) = fixture();
        let root = runtime.path();
        put(root, CORE, b"original");
        changes[1].before = Some(hash("original"));
        let error = apply(root, &staged, &changes, &CancellationToken::new(), |file| {
            if file == root.join(CORE) {
                if replacement {
                    fs::rename(file, root.join("displaced")).unwrap();
                    fs::write(file, b"core").unwrap();
                } else {
                    fs::write(file, b"mine").unwrap();
                }
                bail!("Injected failure")
            }
            Ok(())
        })
        .unwrap_err();
        assert!(error.to_string().contains("incomplete"), "{error:#}");
        assert_eq!(
            fs::read(root.join(CORE)).unwrap(),
            if replacement { b"core" } else { b"mine" }
        );
        let recovery = recovered(root);
        assert_eq!(recovery.len(), 1);
        let original = fs::read_dir(&recovery[0])
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(fs::read(original).unwrap(), b"original");
        assert!(!root.join(DATA).exists());
        assert!(!root.join(VEHICLES).exists());
    }
}

#[test]
fn parking_an_updated_plugin_during_commit_does_not_reactivate_it_on_rollback() {
    let (runtime, staged, mut changes) = fixture();
    let root = runtime.path();
    put(root, VEHICLES, b"old");
    changes[2].before = Some(hash("old"));
    let disabled = root.join(format!("{VEHICLES}.off"));
    let error = apply(root, &staged, &changes, &CancellationToken::new(), |file| {
        if file == root.join(ASSET) {
            fs::rename(root.join(VEHICLES), &disabled)?;
        }
        Ok(())
    })
    .unwrap_err();
    assert!(error.to_string().contains("incomplete"), "{error:#}");
    assert!(!root.join(VEHICLES).exists());
    assert_eq!(fs::read(disabled).unwrap(), b"vehicles");
    assert!(!root.join(RECEIPT).exists());
    let recovery = recovered(root);
    assert_eq!(recovery.len(), 1);
    let original = fs::read_dir(&recovery[0])
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(fs::read(original).unwrap(), b"old");
}

#[test]
fn a_modified_backup_is_kept_after_publication() {
    let (runtime, staged, mut changes) = fixture();
    let root = runtime.path();
    put(root, CORE, b"old");
    changes[1].before = Some(hash("old"));
    let mut backup = PathBuf::new();
    let error = apply(root, &staged, &changes, &CancellationToken::new(), |file| {
        if file == root.join(CORE) {
            let recovery = recovered(root);
            backup = fs::read_dir(&recovery[0])?.next().unwrap()?.path();
            fs::write(&backup, b"edited")?;
        }
        Ok(())
    })
    .unwrap_err();
    assert!(error.to_string().contains("remaining backups"), "{error:#}");
    assert_eq!(fs::read(root.join(CORE)).unwrap(), b"core");
    assert_eq!(fs::read(root.join(RECEIPT)).unwrap(), b"record");
    assert_eq!(fs::read(backup).unwrap(), b"edited");
}

#[test]
fn newly_arriving_asset_survives_no_replace_failure() {
    let (runtime, staged, changes) = fixture();
    let root = runtime.path();
    assert!(
        apply(root, &staged, &changes, &CancellationToken::new(), |file| {
            if file == root.join(VEHICLES) {
                put(root, ASSET, b"keep");
            }
            Ok(())
        })
        .is_err()
    );
    assert_eq!(fs::read(root.join(ASSET)).unwrap(), b"keep");
    for path in [CORE, VEHICLES, DATA, RECEIPT] {
        assert!(!root.join(path).exists());
    }
    assert!(staged.join(ASSET).is_file());
}

#[test]
fn updates_and_removes_disabled_plugins_without_activating_them() {
    for suffix in ["off", "disabled"] {
        let (runtime, staged, _) = fixture();
        let root = runtime.path();
        let path = format!("{VEHICLES}.{suffix}");
        fs::remove_file(staged.join(VEHICLES)).unwrap();
        put(root, &path, b"old");
        put(&staged, &path, b"new");
        let cancel = CancellationToken::new();
        assert_eq!(inspect(root, &path, &cancel).unwrap(), Some(hash("old")));
        assert!(inspect(root, VEHICLES, &cancel).is_err());
        reconcile(
            root,
            &staged,
            &[change(&path, Some("old"), Some("new"))],
            &cancel,
        )
        .unwrap();
        assert!(!root.join(VEHICLES).exists());
        assert_eq!(fs::read(root.join(&path)).unwrap(), b"new");
        put(root, VEHICLES, b"active");
        let remove = [change(&path, Some("new"), None)];
        assert!(reconcile(root, &staged, &remove, &cancel).is_err());
        fs::remove_file(root.join(VEHICLES)).unwrap();
        reconcile(root, &staged, &remove, &cancel).unwrap();
        assert_eq!(inspect(root, &path, &cancel).unwrap(), None);
    }
}

#[test]
fn rejects_parked_names_case_aliases_and_blocked_parents() {
    for path in [
        "Mods/vickimod_core.dll",
        "mods/VICKIMOD_CORE.dll",
        "mods/VICKIMOD_CORE.DLL.DISABLED",
        "mods/vickimod_vehicles.asi.Off",
        "mods/vickimod/catalog",
        "mods/vickimod/vehicle-assets",
        "mods/vickimod/vehicle-assets/CATALOG.json",
        "VIckiMOD-install.json",
    ] {
        let (runtime, staged, changes) = fixture();
        put(runtime.path(), path, b"mine");
        assert!(
            reconcile(runtime.path(), &staged, &changes, &CancellationToken::new()).is_err(),
            "{path}"
        );
        assert_eq!(fs::read(runtime.path().join(path)).unwrap(), b"mine");
    }
}

#[test]
fn no_paths_can_escape_or_share_owned_destinations() {
    let (runtime, staged, mut changes) = fixture();
    for path in [
        "../x",
        "settings.json",
        "mods/../x",
        "mods/a\\x",
        "mods/C:/x",
        "mods//x",
        "mods/a.",
        "mods/",
        "mods/VICKIMOD_CORE.dll",
        "mods/vickimod_core.dll.disabled",
        "mods/VICKIMOD/new.json",
        "mods/vickimod/vehicle-assets/catalog.json/another",
        "mods/vickimod/test.dll.disabled",
        "mods/new.json.off",
        "mods/another/",
    ] {
        changes.insert(0, change(path, None, Some("bad")));
        assert!(validate(&changes).is_err(), "{path}");
        changes.remove(0);
    }
    let elsewhere = tempfile::tempdir().unwrap();
    assert!(
        reconcile(
            runtime.path(),
            elsewhere.path(),
            &changes,
            &CancellationToken::new()
        )
        .is_err()
    );
    changes.swap(0, 4);
    assert!(reconcile(runtime.path(), &staged, &changes, &CancellationToken::new()).is_err());
    assert!(!runtime.path().join("mods").exists());
}

#[test]
fn hard_links_in_staging_or_existing_destinations_are_rejected() {
    for staging in [true, false] {
        let (runtime, staged, mut changes) = fixture();
        let root = runtime.path();
        if staging {
            fs::hard_link(staged.join(ASSET), root.join("external")).unwrap();
        } else {
            put(root, CORE, b"core");
            fs::hard_link(root.join(CORE), root.join("external")).unwrap();
            changes[1].before = Some(hash("core"));
        }
        let error = reconcile(root, &staged, &changes, &CancellationToken::new()).unwrap_err();
        assert!(error.to_string().contains("Hard-linked"), "{error:#}");
        assert!(!root.join(DATA).exists());
        assert!(root.join("external").is_file());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn linked_parent_and_dangling_leaf_never_receive_files() {
    use std::os::unix::fs::symlink;
    for path in ["mods/vickimod", "mods/vickimod_core.dll"] {
        let (runtime, staged, changes) = fixture();
        let outside = tempfile::tempdir().unwrap();
        let root = runtime.path();
        fs::create_dir(root.join("mods")).unwrap();
        let target = if path == CORE {
            outside.path().join("dangling")
        } else {
            outside.path().to_owned()
        };
        symlink(target, root.join(path)).unwrap();
        assert!(reconcile(root, &staged, &changes, &CancellationToken::new()).is_err());
        assert!(fs::read_dir(outside.path()).unwrap().next().is_none());
    }
}

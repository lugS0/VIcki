use super::*;

const CORE: &str = "mods/six_core.dll";
const VEHICLES: &str = "mods/six_vehicles.asi";
const DATA: &str = "mods/six_mods/catalog/data.json";
const ASSETS: &str = "mods/six_mods/vehicle-assets/";

fn put(root: &Path, name: &str, bytes: &[u8]) {
    let file = root.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, bytes).unwrap();
}

fn fixture() -> (tempfile::TempDir, PathBuf, Vec<String>) {
    let runtime = tempfile::tempdir().unwrap();
    let staged = runtime.path().join("work/unpacked");
    put(&staged, CORE, b"core");
    put(&staged, VEHICLES, b"vehicles");
    put(&staged, DATA, b"catalog");
    put(&staged, &format!("{ASSETS}catalog.json"), b"assets");
    (
        runtime,
        staged,
        [ASSETS, CORE, VEHICLES, DATA].map(String::from).to_vec(),
    )
}

#[test]
fn adds_only_missing_files_and_publishes_assets_last() {
    let (runtime, staged, paths) = fixture();
    let root = runtime.path();
    put(root, CORE, b"core");
    put(root, "mods/six_mods/settings.json", b"personal");
    let core = Handle::from_path(root.join(CORE)).unwrap();
    let mut order = Vec::new();
    let counts = apply(root, &staged, &paths, &CancellationToken::new(), |added| {
        assert!(!root.join(ASSETS).exists());
        order.push(added.to_owned());
        Ok(())
    })
    .unwrap();
    assert_eq!(counts, (3, 1));
    assert_eq!(order, [root.join(DATA), root.join(VEHICLES)]);
    assert_eq!(core, Handle::from_path(root.join(CORE)).unwrap());
    assert_eq!(
        fs::read(root.join("mods/six_mods/settings.json")).unwrap(),
        b"personal"
    );
    assert_eq!(
        fs::read(root.join(ASSETS).join("catalog.json")).unwrap(),
        b"assets"
    );
    assert!(!staged.join(ASSETS).exists());
    assert!(preflight(root, &paths).is_err());
}

#[test]
fn matching_regular_files_are_reused_but_conflicts_undo_all_new_files() {
    let (runtime, staged, paths) = fixture();
    let root = runtime.path();
    put(root, VEHICLES, b"Vehicles");
    let error = commit(root, &staged, &paths, &CancellationToken::new()).unwrap_err();
    assert!(error.to_string().contains("differs"), "{error:#}");
    assert_eq!(fs::read(root.join(VEHICLES)).unwrap(), b"Vehicles");
    assert!(!root.join(CORE).exists());
    assert!(!root.join("mods/six_mods").exists());
    assert!(staged.join(ASSETS).is_dir());
}

#[test]
fn cancellation_before_final_move_restores_an_empty_installation() {
    let (runtime, staged, paths) = fixture();
    let root = runtime.path();
    let cancel = CancellationToken::new();
    let error = apply(root, &staged, &paths, &cancel, |file| {
        if file == root.join(VEHICLES) {
            cancel.cancel();
        }
        Ok(())
    })
    .unwrap_err();
    assert!(error.to_string().contains("canceled"), "{error:#}");
    assert!(!root.join("mods").exists());
    assert!(staged.join(ASSETS).is_dir());
}

#[test]
fn rollback_preserves_replacements_even_with_identical_bytes_and_in_place_edits() {
    for replacement in [true, false] {
        let (runtime, staged, paths) = fixture();
        let root = runtime.path();
        let error = apply(root, &staged, &paths, &CancellationToken::new(), |file| {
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
        assert!(!root.join(DATA).exists());
        assert!(!root.join(VEHICLES).exists());
    }
}

#[test]
fn newly_arriving_asset_directory_survives_no_replace_failure() {
    let (runtime, staged, paths) = fixture();
    let root = runtime.path();
    let other = format!("{ASSETS}mine.json");
    let error = apply(root, &staged, &paths, &CancellationToken::new(), |file| {
        if file == root.join(VEHICLES) {
            put(root, &other, b"keep");
        }
        Ok(())
    })
    .unwrap_err();
    assert!(error.to_string().contains("already exists"), "{error:#}");
    assert_eq!(fs::read(root.join(other)).unwrap(), b"keep");
    for path in [CORE, VEHICLES, DATA] {
        assert!(!root.join(path).exists());
    }
    assert!(staged.join(ASSETS).is_dir());
}

#[test]
fn preflight_rejects_parked_names_case_aliases_and_blocked_parents() {
    for path in [
        "Mods/six_core.dll",
        "mods/SIX_CORE.dll",
        "mods/SIX_CORE.DLL.DISABLED",
        "mods/six_vehicles.asi.Off",
        "mods/six_mods/catalog",
        "mods/six_mods/vehicle-assets",
    ] {
        let (runtime, _, paths) = fixture();
        put(runtime.path(), path, b"mine");
        assert!(preflight(runtime.path(), &paths).is_err(), "{path}");
        assert_eq!(fs::read(runtime.path().join(path)).unwrap(), b"mine");
    }
}

#[test]
fn no_paths_can_escape_or_share_owned_destinations() {
    let (runtime, _, paths) = fixture();
    for path in [
        "../x",
        "mods/../x",
        "mods/a\\x",
        "mods/C:/x",
        "mods//x",
        "mods/a.",
        "mods/",
        "mods/SIX_CORE.dll",
        "mods/six_core.dll.disabled",
        "mods/SIX_mods/new.json",
        "mods/six_mods/vehicle-assets/hidden.json",
        "mods/another/",
    ] {
        let mut bad = paths.clone();
        bad.push(path.into());
        assert!(preflight(runtime.path(), &bad).is_err(), "{path}");
    }
    let elsewhere = tempfile::tempdir().unwrap();
    assert!(
        commit(
            runtime.path(),
            elsewhere.path(),
            &paths,
            &CancellationToken::new()
        )
        .is_err()
    );
    assert!(!runtime.path().join("mods").exists());
}

#[test]
fn hard_links_in_staging_or_existing_destinations_are_rejected() {
    for staging in [true, false] {
        let (runtime, staged, paths) = fixture();
        let root = runtime.path();
        if staging {
            fs::hard_link(
                staged.join(ASSETS).join("catalog.json"),
                root.join("external"),
            )
            .unwrap();
        } else {
            put(root, CORE, b"core");
            fs::hard_link(root.join(CORE), root.join("external")).unwrap();
        }
        let error = commit(root, &staged, &paths, &CancellationToken::new()).unwrap_err();
        assert!(error.to_string().contains("Hard-linked"), "{error:#}");
        assert!(!root.join(DATA).exists());
        assert!(root.join("external").is_file());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn linked_parent_and_dangling_leaf_never_receive_files() {
    use std::os::unix::fs::symlink;
    for path in ["mods/six_mods", "mods/six_core.dll"] {
        let (runtime, staged, paths) = fixture();
        let outside = tempfile::tempdir().unwrap();
        let root = runtime.path();
        fs::create_dir(root.join("mods")).unwrap();
        let target = if path == CORE {
            outside.path().join("dangling")
        } else {
            outside.path().to_owned()
        };
        symlink(target, root.join(path)).unwrap();
        assert!(commit(root, &staged, &paths, &CancellationToken::new()).is_err());
        assert!(fs::read_dir(outside.path()).unwrap().next().is_none());
    }
}

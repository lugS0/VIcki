use super::*;

const GPS: &str = "mods/vickimod_gps.asi";
const STORY: &str = "mods/vickimod_story.asi";
const INTERIOR_ASI: &str = "mods/vickimod_interiors.asi";

fn remove(root: &Path, ids: &[&str], remove_data: bool) -> Result<Removed> {
    let snapshot = state(root)?;
    let preview = snapshot.status(root, None)?.unwrap();
    let work = tempfile::tempdir_in(root)?;
    snapshot.remove_plugins(
        &preview,
        &ids.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        remove_data,
        work.path(),
        &CancellationToken::new(),
    )
}

#[test]
fn only_whole_installed_plugins_can_be_removed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    apply(root, &split_package("interiors")?, Some(b"generated"))?;
    let receipt = fs::read(root.join(receipt::FILE))?;
    for ids in [
        &[][..],
        &[""],
        &["core"],
        &["interiors", "core"],
        &["interiors", "interiors"],
        &[INTERIORS],
        &["interiors/catalog/existing"],
        &["Interiors"],
        &["gps"],
        &["interiors", "gps"],
        &["interiors", "unknown"],
        &[INTERIOR_ASI],
        &["../interiors"],
    ] {
        assert!(remove(root, ids, false).is_err(), "{ids:?}");
        assert_eq!(fs::read(root.join(receipt::FILE))?, receipt);
    }
    assert_eq!(fs::read(root.join(INTERIOR_ASI))?, b"0.1.0");
    assert_eq!(fs::read(root.join(CATALOG))?, b"generated");
    assert!(root.join(CORE).is_file());
    Ok(())
}

#[test]
fn partial_removal_keeps_core_settings_other_plugins_and_reusable_data() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let interiors = split_package("interiors")?;
    apply(root, &interiors, Some(b"generated"))?;
    for id in ["gps", "story", "vehicles"] {
        apply(root, &split_package(id)?, None)?;
    }
    let settings = root.join("mods/vickimod/gps.json");
    fs::write(&settings, b"personal")?;
    let disabled_gps = format!("{GPS}.disabled");
    let disabled_story = format!("{STORY}.off");
    fs::rename(root.join(GPS), root.join(&disabled_gps))?;
    fs::rename(root.join(STORY), root.join(&disabled_story))?;
    assert_eq!(
        state(root)?.status(root, None)?.unwrap().generated_plugins,
        ["interiors"]
    );
    let result = remove(root, &["gps", "vehicles"], true)?;
    assert_eq!(result.removed, 2);
    assert!(!root.join(&disabled_gps).exists() && !root.join(PLUGIN).exists());
    let remaining = state(root)?;
    let status = remaining.status(root, None)?.unwrap();
    assert_eq!(status.disabled, [disabled_story.as_str()]);
    assert!(status.missing.is_empty() && status.modified.is_empty());
    let record = remaining.record.unwrap();
    assert_eq!(record.package_pins.len(), 3);
    for id in ["core", "story", "interiors"] {
        assert_eq!(record.package_pins[id], interiors.package_pins[id]);
    }
    assert_eq!(fs::read(root.join(&disabled_story))?, b"0.1.0");
    assert_eq!(fs::read(root.join(INTERIOR_ASI))?, b"0.1.0");
    assert_eq!(remove(root, &["interiors"], false)?.removed, 1);
    assert!(!root.join(INTERIOR_ASI).exists());
    let retained = state(root)?;
    assert_eq!(retained.reuse_package(&interiors)?, [INTERIORS]);
    assert_eq!(retained.record.unwrap().selections, ["core", "story"]);
    assert_eq!(fs::read(root.join(CATALOG))?, b"generated");
    assert_eq!(apply(root, &interiors, None)?.installed, 1);
    assert_eq!(remove(root, &["interiors"], true)?.removed, 2);
    assert!(!root.join(CATALOG).exists());
    assert!(root.join(&disabled_story).is_file());
    assert_eq!(remove(root, &["story"], false)?.removed, 1);
    let core = state(root)?.record.unwrap();
    assert_eq!(core.selections, ["core"]);
    assert!(core.assets.is_empty());
    assert_eq!(core.package_pins.len(), 1);
    assert_eq!(core.package_pins["core"], interiors.package_pins["core"]);
    assert_eq!(fs::read(root.join(CORE))?, b"unchanged");
    assert_eq!(fs::read(settings)?, b"personal");
    Ok(())
}

#[test]
fn missing_changed_and_preexisting_plugins_are_safely_untracked() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("mods"))?;
    fs::write(root.join(PLUGIN), b"0.1.0")?;
    for id in ["vehicles", "gps", "story"] {
        apply(root, &split_package(id)?, None)?;
    }
    assert!(!state(root)?.record.unwrap().files[PLUGIN].owned);
    fs::write(root.join(GPS), b"my build")?;
    fs::remove_file(root.join(STORY))?;
    let removed = remove(root, &["vehicles", "gps", "story"], false)?;
    assert_eq!(removed.removed, 0);
    let remaining = state(root)?.status(root, None)?.unwrap();
    assert_eq!(remaining.selections, ["core"]);
    assert!(remaining.modified.is_empty() && remaining.missing.is_empty());
    assert!(remaining.shared_core);
    assert_eq!(fs::read(root.join(GPS))?, b"my build");
    assert_eq!(fs::read(root.join(PLUGIN))?, b"0.1.0");
    assert!(!root.join(STORY).exists());
    assert!(root.join(CORE).is_file());
    Ok(())
}

#[test]
fn legacy_removal_spares_modified_and_unowned_catalogs() -> Result<()> {
    for preexisting in [true, false] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let catalog = root.join(CATALOG);
        if preexisting {
            fs::create_dir_all(catalog.parent().unwrap())?;
            fs::write(&catalog, b"catalog")?;
        }
        apply(root, &package("0.1.0", "interiors")?, Some(b"catalog"))?;
        let before = state(root)?.status(root, None)?.unwrap();
        assert_eq!(before.generated_plugins.is_empty(), preexisting);
        if !preexisting {
            fs::write(&catalog, b"edited")?;
        }
        let expected = fs::read(&catalog)?;
        assert_eq!(remove(root, &["interiors"], true)?.removed, 1);
        assert_eq!(fs::read(&catalog)?, expected);
        let record = state(root)?.record.unwrap();
        assert_eq!(record.selections, ["core"]);
        assert!(record.package_pins.is_empty());
        assert!(root.join(CORE).is_file());
    }
    Ok(())
}

#[test]
fn unmanaged_plugin_in_either_folder_protects_its_generated_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let extra = tempfile::tempdir()?;
    apply(root, &split_package("interiors")?, Some(b"generated"))?;
    let snapshot = state(root)?;
    let before = snapshot.status(root, Some(extra.path()))?.unwrap();
    fs::write(extra.path().join("VickiMod_Interiors.asi.off"), b"other")?;
    let shared = snapshot.status(root, Some(extra.path()))?.unwrap();
    assert_ne!(before, shared);
    assert!(shared.generated_plugins.is_empty());
    assert_eq!(shared.shared_data_plugins, ["interiors"]);
    let work = tempfile::tempdir_in(root)?;
    let cancel = CancellationToken::new();
    let ids = ["interiors".into()];
    snapshot.remove_plugins(&shared, &ids, true, work.path(), &cancel)?;
    assert_eq!(fs::read(root.join(CATALOG))?, b"generated");
    fs::write(root.join(INTERIOR_ASI), b"manual")?;
    let snapshot = state(root)?;
    let local = snapshot.status(root, None)?.unwrap();
    assert_eq!(local.shared_data_plugins, ["interiors"]);
    assert!(
        snapshot
            .remove_retained(&local, &ids, work.path(), &cancel)
            .is_err()
    );
    assert_eq!(fs::read(root.join(CATALOG))?, b"generated");
    assert_eq!(fs::read(root.join(INTERIOR_ASI))?, b"manual");
    Ok(())
}

#[test]
fn retained_cleanup_cannot_touch_an_active_plugin() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    apply(root, &split_package("interiors")?, Some(b"generated"))?;
    apply(root, &split_package("gps")?, None)?;
    let clean = |ids: &[&str]| {
        let snapshot = state(root)?;
        let preview = snapshot.status(root, None)?.unwrap();
        let work = tempfile::tempdir_in(root)?;
        snapshot.remove_retained(
            &preview,
            &ids.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            work.path(),
            &CancellationToken::new(),
        )
    };
    assert!(clean(&["interiors"]).is_err());
    remove(root, &["interiors"], false)?;
    for ids in [
        &[][..],
        &["gps"],
        &["interiors", "interiors"],
        &["vehicles"],
        &["interiors", "gps"],
    ] {
        assert!(clean(ids).is_err());
    }
    assert_eq!(fs::read(root.join(CATALOG))?, b"generated");
    assert_eq!(clean(&["interiors"])?.removed, 1);
    assert!(!root.join(CATALOG).exists());
    let record = state(root)?.record.unwrap();
    assert_eq!(record.selections, ["core", "gps"]);
    assert_eq!(record.package_pins.len(), 2);
    assert!(record.assets.is_empty());
    assert!(root.join(CORE).exists() && root.join(GPS).exists());
    Ok(())
}

#[test]
fn stale_receipt_restores_selected_plugins_and_catalog() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    apply(root, &split_package("interiors")?, Some(b"generated"))?;
    apply(root, &split_package("gps")?, None)?;
    let snapshot = state(root)?;
    let preview = snapshot.status(root, None)?.unwrap();
    let work = tempfile::tempdir_in(root)?;
    fs::write(root.join(receipt::FILE), b"concurrent change")?;
    assert!(
        snapshot
            .remove_plugins(
                &preview,
                &["gps".into(), "interiors".into()],
                true,
                work.path(),
                &CancellationToken::new()
            )
            .is_err()
    );
    assert_eq!(fs::read(root.join(receipt::FILE))?, b"concurrent change");
    assert_eq!(fs::read(root.join(GPS))?, b"0.1.0");
    assert_eq!(fs::read(root.join(INTERIOR_ASI))?, b"0.1.0");
    assert_eq!(fs::read(root.join(CATALOG))?, b"generated");
    assert_eq!(fs::read(root.join(CORE))?, b"unchanged");
    Ok(())
}

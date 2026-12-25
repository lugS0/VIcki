mod partial;

use super::*;

use crate::{
    mod_dependencies,
    mod_install::{stage, trust},
};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

const PLUGIN: &str = "mods/vickimod_vehicles.asi";
const CORE: &str = "mods/vickimod_core.dll";

// Build a tiny fixture at the post-authentication boundary. These ZIPs are
// never eligible for installation through the public command.
fn package(version: &str, choice: &str) -> Result<Package> {
    let mut doc: serde_json::Value = serde_json::from_str(trust::VICKIMOD)?;
    if let Some(to) = mod_plan::index::plugin_destination(choice)
        && !matches!(choice, "interiors" | "vehicles")
    {
        doc["components"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": choice, "name": choice, "requires": ["core"],
                "install": [{"from": format!("optional/vickimod_{choice}.asi"), "to": to}]
            }));
    }
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    doc["version"] = version.into();
    for component in doc["components"].as_array_mut().unwrap() {
        for install in component["install"].as_array().unwrap() {
            let from = install["from"].as_str().unwrap();
            zip.start_file(from, SimpleFileOptions::default())?;
            zip.write_all(if from.ends_with(".asi") {
                version.as_bytes()
            } else {
                b"unchanged"
            })?;
        }
        if let Some(features) = component.get_mut("features").and_then(|v| v.as_array_mut()) {
            let tool = &mut features[0]["prepare"][0];
            for (path, pin) in [("path", "sha256"), ("linuxPath", "linuxSha256")] {
                if let Some(name) = tool[path].as_str() {
                    zip.start_file(name, SimpleFileOptions::default())?;
                    zip.write_all(b"unused")?;
                    tool[pin] = hash(b"unused").into();
                }
            }
        }
    }
    let archive = zip.finish()?.into_inner();
    doc["package"]["sha256"] = hash(&archive).into();
    let dir = tempfile::tempdir()?;
    let json = dir.path().join("vicki-mod.json");
    let path = dir.path().join("vickimod-win64.zip");
    fs::write(&path, archive)?;
    fs::write(&json, doc.to_string())?;
    let review = mod_dependencies::review(&json, &path, None)?;
    assert_eq!(review.trust, super::super::Trust::Unverified);
    let plan = mod_plan::plan(&doc.to_string(), &[choice.into()])?;
    let payload = payload(&review.archive, &plan)?;
    Ok(Package {
        archive: review.archive,
        trust: review.trust,
        version: review.catalog.version().into(),
        digest: review.catalog.package_digest().into(),
        package_pins: BTreeMap::new(),
        split: false,
        plan,
        payload,
        catalog_path: None,
    })
}

fn split_package(choice: &str) -> Result<Package> {
    split_release("0.1.0", choice)
}

fn split_release(version: &str, choice: &str) -> Result<Package> {
    let mut package = package(version, choice)?;
    package.trust = super::super::Trust::Signed;
    package.split = true;
    package.digest = hash(version.as_bytes());
    package.package_pins = mod_plan::index::PACKAGES
        .into_iter()
        .map(|id| (id.to_owned(), hash(format!("{version}/{id}").as_bytes())))
        .collect();
    Ok(package)
}

fn apply(root: &Path, package: &Package, generated: Option<&[u8]>) -> Result<Summary> {
    let cancel = CancellationToken::new();
    let mut snapshot = Snapshot::load(root, &cancel)?;
    let review = snapshot.review(package, root, &cancel)?;
    let preview = Preview {
        runtime: root.to_owned(),
        reused_assets: review.reused_assets,
        paths: package.plan.destinations(),
        tool: None,
        catalog: None,
        ..super::super::tests::preview()
    };
    let work = tempfile::tempdir_in(root)?;
    let mut files = stage::prepare(
        package,
        &preview,
        root,
        work.path(),
        &cancel,
        &|_| unreachable!(),
    )?;
    if let Some(bytes) = generated {
        let dest = files.root.join(CATALOG);
        fs::create_dir_all(dest.parent().unwrap())?;
        fs::write(dest, bytes)?;
        files.generated.insert(CATALOG.into(), hash(bytes));
    }
    snapshot.commit(package, &preview, files, &cancel)
}

fn state(root: &Path) -> Result<Snapshot> {
    Snapshot::load(root, &CancellationToken::new())
}

fn uninstall(root: &Path, data: bool) -> Result<Removed> {
    let current = state(root)?;
    let preview = current.status(root, None)?.unwrap();
    let dir = tempfile::tempdir_in(root)?;
    current.remove(&preview, data, dir.path(), &CancellationToken::new())
}

#[test]
#[ignore = "Set VICKIMOD_PREVIEW to the unsigned VIckiMOD build output"]
fn vickimod_preview_clean_install() -> Result<()> {
    use super::super::Trust;

    let dir = PathBuf::from(std::env::var_os("VICKIMOD_PREVIEW").context("Missing preview")?);
    let json = dir.join("vicki-mod.json");
    let zip = dir.join("vickimod-win64.zip");
    let review = mod_dependencies::review(&json, &zip, None)?;
    assert_eq!(review.trust, Trust::Unverified);
    let selections = ["vehicles".to_owned()];
    assert!(Package::open(&json, &zip, &review.manifest, &selections, None).is_err());
    assert!(super::super::current_recipe(&review.catalog)?);

    // Test only the local file transaction below the approval boundary.
    // Use the base Vehicles selection so neither preparation tool runs.
    let plan = mod_plan::plan(&review.manifest, &selections)?;
    assert!(plan.downloads.is_empty() && plan.catalog_generator().is_none());
    let package = Package {
        payload: payload(&review.archive, &plan)?,
        archive: review.archive,
        trust: review.trust,
        version: review.catalog.version().into(),
        digest: review.catalog.package_digest().into(),
        package_pins: BTreeMap::new(),
        split: false,
        plan,
        catalog_path: None,
    };
    assert!(package.payload.contains_key(CORE) && package.payload.contains_key(PLUGIN));
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let result = apply(root, &package, None)?;
    let count = package.payload.len();
    assert_eq!((result.installed, result.reused), (count, 0));
    for (path, digest) in &package.payload {
        assert_eq!(&hash(&fs::read(root.join(path))?), digest);
    }
    assert!(!root.join("mods/vickimod_interiors.asi").exists());
    assert!(!root.join("tools").exists());
    let repeated = apply(root, &package, None)?;
    assert_eq!((repeated.installed, repeated.reused), (0, count));
    let removed = uninstall(root, true)?;
    assert_eq!((removed.removed, removed.kept), (count, 0));
    assert!(state(root)?.record.is_none());
    assert!(package.payload.keys().all(|name| !root.join(name).exists()));
    Ok(())
}

#[test]
fn legacy_and_malformed_package_inventories() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    apply(root, &package("0.1.0", "core")?, None)?;
    let path = root.join(receipt::FILE);
    assert!(!fs::read_to_string(&path)?.contains("packagePins"));
    assert!(state(root)?.record.unwrap().package_pins.is_empty());

    let first = split_package("gps")?;
    apply(root, &first, None)?;
    let mut doc: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    let original = doc.as_object_mut().unwrap().remove("packagePins").unwrap();
    let core = &first.package_pins["core"];
    let gps = &first.package_pins["gps"];
    assert_eq!(original, serde_json::json!({"core": core, "gps": gps}));

    // Old split receipts still support adding another plugin from the same index.
    fs::write(&path, serde_json::to_vec(&doc)?)?;
    assert!(state(root)?.record.unwrap().package_pins.is_empty());
    apply(root, &split_package("story")?, None)?;
    let restored = state(root)?.record.unwrap().package_pins;
    assert_eq!(restored.len(), 3);
    assert_eq!(&restored["gps"], gps);

    for pins in [
        serde_json::json!({}),
        serde_json::json!({"core": core}),
        serde_json::json!({"core": core, "gps": "A".repeat(64)}),
        serde_json::json!({"core": core, "gps": "bad"}),
        serde_json::json!({"core": core, "gps": gps, "story": gps}),
        serde_json::json!({"core": core, "gps": gps, "other": gps}),
        serde_json::json!({"core": core, "gps": gps, "interiors/catalog": gps}),
    ] {
        doc["packagePins"] = pins;
        fs::write(&path, serde_json::to_vec(&doc)?)?;
        assert!(state(root).is_err());
    }
    let duplicate = format!(r#"{{"core":"{core}","gps":"{gps}","gps":"{gps}"}}"#);
    assert!(
        serde_json::from_str::<Receipt>(
            &doc.to_string()
                .replace(&doc["packagePins"].to_string(), &duplicate)
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn split_update_refreshes_pins_and_keeps_catalog_and_unowned_core() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("mods"))?;
    fs::write(root.join(CORE), b"unchanged")?;
    let original = split_package("interiors")?;
    assert_eq!(state(root)?.receipt_digest(), None);
    apply(root, &original, Some(b"generated"))?;
    let before = state(root)?.receipt_digest().unwrap();
    let next = split_release("0.2.0", "interiors")?;
    let summary = apply(root, &next, None)?;
    assert_eq!((summary.installed, summary.reused), (1, 11));
    let updated = state(root)?;
    assert_ne!(updated.receipt_digest().unwrap(), before);
    let record = updated.record.unwrap();
    assert_eq!(record.version, "0.2.0");
    assert!(!record.files[CORE].owned);
    assert_eq!(record.package_pins.len(), 2);
    for id in ["core", "interiors"] {
        assert_eq!(record.package_pins[id], next.package_pins[id]);
    }
    assert_eq!(fs::read(root.join(CATALOG))?, b"generated");
    uninstall(root, false)?;
    assert!(state(root)?.record.unwrap().package_pins.is_empty());
    assert!(!fs::read_to_string(root.join(receipt::FILE))?.contains("packagePins"));
    assert_eq!(fs::read(root.join(CORE))?, b"unchanged");
    Ok(())
}

#[test]
fn adding_split_plugins_preserves_ownership_disablement_and_required_assets() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("mods"))?;
    fs::write(root.join(CORE), b"unchanged")?;
    let interiors = split_package("interiors")?;
    apply(root, &interiors, Some(b"generated"))?;
    let parked = "mods/vickimod_interiors.asi.off";
    fs::rename(root.join("mods/vickimod_interiors.asi"), root.join(parked))?;
    for id in [
        "activities",
        "coop",
        "districts",
        "gps",
        "properties",
        "robberies",
        "story",
        "vehicles",
    ] {
        let added = apply(root, &split_package(id)?, None)?;
        assert_eq!((added.installed, added.reused), (1, 10));
    }
    let all = state(root)?.status(root, None)?.unwrap();
    assert_eq!(all.selections.len(), 11);
    assert_eq!(all.disabled, [parked]);
    assert!(all.missing.is_empty() && all.modified.is_empty());
    assert_eq!(state(root)?.reuse_package(&interiors)?, [INTERIORS]);
    assert_eq!(apply(root, &interiors, None)?.reused, 12);
    assert_eq!(fs::read(root.join(CATALOG))?, b"generated");
    let removed = uninstall(root, true)?;
    assert_eq!((removed.removed, removed.kept), (19, 1));
    assert_eq!(fs::read(root.join(CORE))?, b"unchanged");
    assert!(!root.join(parked).exists() && !root.join(CATALOG).exists());
    Ok(())
}

#[test]
fn partial_install_requires_the_same_index_and_intact_omitted_plugins() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    apply(root, &split_package("interiors")?, Some(b"catalog"))?;
    let original = fs::read(root.join(receipt::FILE))?;
    let mut gps = split_package("gps")?;
    gps.split = false;
    assert!(apply(root, &gps, None).is_err());
    gps.split = true;
    gps.version = "0.1.1".into();
    assert!(apply(root, &gps, None).is_err());
    gps.version = "0.1.0".into();
    gps.digest = hash(b"other release");
    assert!(apply(root, &gps, None).is_err());
    let gps = split_package("gps")?;
    for path in ["mods/vickimod_interiors.asi", CATALOG] {
        let target = root.join(path);
        let bytes = fs::read(&target)?;
        fs::write(&target, b"modified")?;
        assert!(apply(root, &gps, None).is_err());
        fs::remove_file(&target)?;
        assert!(apply(root, &gps, None).is_err());
        fs::write(&target, bytes)?;
    }
    assert!(!root.join("mods/vickimod_gps.asi").exists());
    assert_eq!(fs::read(root.join(receipt::FILE))?, original);
    Ok(())
}

#[test]
fn update_and_repair_preserve_disabled_plugins_and_unmanaged_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir_all(root.join(DATA))?;
    let settings = root.join("mods/vickimod/vehicles.json");
    fs::write(&settings, b"my settings")?;
    fs::write(root.join(CORE), b"unchanged")?;
    let first = package("0.1.0", "vehicles")?;
    let initial = apply(root, &first, None)?;
    assert_eq!((initial.installed, initial.reused), (10, 1));
    let parked = format!("{PLUGIN}.disabled");
    fs::rename(root.join(PLUGIN), root.join(&parked))?;
    let example = "mods/vickimod/gps.example.json";
    fs::remove_file(root.join(example))?;
    let current = state(root)?.status(root, None)?.unwrap();
    assert_eq!(current.owned, 10);
    assert_eq!(current.missing, [example]);
    assert_eq!(current.disabled, std::slice::from_ref(&parked));
    assert!(apply(root, &package("0.2.0", "core")?, None).is_err());
    let update = package("0.2.0", "vehicles")?;
    let review = state(root)?.review(&update, root, &CancellationToken::new())?;
    assert_eq!(review.replaced, std::slice::from_ref(&parked));
    assert_eq!(review.repaired, [example]);
    let result = apply(root, &update, None)?;
    assert_eq!((result.installed, result.reused), (2, 9));
    assert_eq!(fs::read(root.join(&parked))?, b"0.2.0");
    assert!(!root.join(PLUGIN).exists());
    assert_eq!(fs::read(root.join(example))?, b"unchanged");
    assert_eq!(state(root)?.status(root, None)?.unwrap().version, "0.2.0");
    let removed = uninstall(root, true)?;
    assert_eq!((removed.removed, removed.kept), (10, 1));
    assert!(!root.join(&parked).exists());
    assert_eq!(fs::read(root.join(CORE))?, b"unchanged");
    assert_eq!(fs::read(settings)?, b"my settings");
    assert!(state(root)?.status(root, None)?.is_none());
    Ok(())
}

#[test]
fn modified_plugin_is_never_replaced_and_keeps_its_shared_core() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let pkg = package("0.1.0", "vehicles")?;
    apply(root, &pkg, None)?;
    fs::write(root.join(PLUGIN), b"manual edit")?;
    let changed = state(root)?.status(root, None)?.unwrap();
    assert_eq!(changed.modified, [PLUGIN]);
    assert!(changed.shared_core);
    assert!(apply(root, &pkg, None).is_err());
    assert_eq!(uninstall(root, true)?.removed, 0);
    assert_eq!(fs::read(root.join(PLUGIN))?, b"manual edit");
    assert!(root.join(CORE).exists());
    assert!(!root.join(receipt::FILE).exists());
    Ok(())
}

#[test]
fn retained_catalog_survives_reinstall_and_rebuilds_only_when_required() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let original = package("0.1.0", "interiors")?;
    let next = package("0.2.0", "interiors")?;
    apply(root, &original, Some(b"generated fixture"))?;
    let current = state(root)?;
    assert_eq!(current.reuse(&next.plan)?, [INTERIORS]);
    let local = package("0.2.0", "interiors/catalog/existing")?;
    assert!(current.reuse(&local.plan)?.is_empty());
    let removed = uninstall(root, false)?;
    assert_eq!((removed.removed, removed.kept), (11, 1));
    let retained = state(root)?;
    let status = retained.status(root, None)?.unwrap();
    assert!(status.selections.is_empty());
    assert_eq!(status.generated, 1);
    assert_eq!(retained.reuse(&next.plan)?, [INTERIORS]);
    apply(root, &package("0.2.0", "core")?, None)?;
    assert_eq!(apply(root, &next, None)?.reused, 11);
    for field in ["game", "version", "format", "inputs"] {
        let mut snapshot = state(root)?;
        let key = snapshot
            .record
            .as_mut()
            .unwrap()
            .assets
            .get_mut(INTERIORS)
            .unwrap();
        match field {
            "game" => key.game_build = "1.1.0.0".into(),
            "version" => key.data_version = "2.0.0".into(),
            "format" => key.data_format += 1,
            _ => key.inputs.push("b".repeat(64)),
        }
        assert!(snapshot.reuse(&next.plan)?.is_empty(), "{field}");
    }
    fs::remove_file(root.join(CATALOG))?;
    assert!(state(root)?.reuse(&next.plan)?.is_empty());
    assert_eq!(apply(root, &next, Some(b"repaired"))?.installed, 1);
    uninstall(root, true)?;
    assert!(!root.join(CATALOG).exists() && !root.join(receipt::FILE).exists());
    Ok(())
}

#[test]
fn receipt_cannot_target_settings_or_invent_generated_vehicle_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    apply(root, &package("0.1.0", "core")?, None)?;
    let original = state(root)?.record.unwrap();
    for path in [
        "../settings.json",
        "mods/vickimod/vehicles.json",
        "mods/other.asi",
        "mods/vickimod_gps.asi",
        "mods/vickimod/vehicle-assets/stream/keep.bin",
        CATALOG,
    ] {
        let mut record = original.clone();
        record.files.insert(
            path.into(),
            Entry {
                sha256: hash(b"x"),
                owned: true,
            },
        );
        fs::write(root.join(receipt::FILE), serde_json::to_vec(&record)?)?;
        assert!(state(root).is_err(), "{path}");
    }
    Ok(())
}

#[test]
fn vehicle_cache_can_survive_removal_without_blocking_reinstall() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let assets = dir.path().join(VEHICLES);
    fs::create_dir_all(assets.join("stream"))?;
    fs::write(assets.join("stream/user.bin"), b"cache")?;
    check_unmanaged_assets(&assets)?;
    fs::write(assets.join("catalog.json"), b"unmanaged")?;
    assert!(check_unmanaged_assets(&assets).is_err());
    Ok(())
}

#[test]
fn keep_core_for_dll_plugins_in_both_mod_folders() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let extra = tempfile::tempdir()?;
    let pkg = package("0.1.0", "core")?;
    apply(root, &pkg, None)?;
    let installed = state(root)?;
    assert!(installed.unmanaged_plugins(root, None)?.is_empty());
    fs::write(extra.path().join("vickimod_gps.dll.off"), b"other plugin")?;
    assert!(
        !installed
            .unmanaged_plugins(root, Some(extra.path()))?
            .is_empty()
    );
    fs::write(root.join("mods/vickimod_story.dll.disabled"), b"local plugin")?;
    assert_eq!(uninstall(root, true)?.removed, 0);
    assert_eq!(fs::read(root.join(CORE))?, b"unchanged");
    Ok(())
}

#[test]
fn managed_plan_counts_only_files_that_need_preparation() -> Result<()> {
    let choices = [NAMES.to_owned(), "interiors".into()];
    let mut plan = mod_plan::plan_for_reuse(trust::VICKIMOD, &choices)?;
    assert_eq!(plan.downloads.len(), 2);
    assert_eq!(plan.asset_keys()[LOGOS].inputs.len(), 2);
    let mut current = Snapshot::default();
    let mut record = Receipt::new(&package("0.1.0", "core")?);
    let mut logos = split_package(NAMES)?;
    current.record = Some(Receipt::new(&logos));
    logos.plan = mod_plan::plan_for_reuse(trust::VICKIMOD, &[LOGOS.into()])?;
    assert!(current.reuse_package(&logos).is_err());
    record.selections.clear();
    record
        .assets
        .insert(LOGOS.into(), plan.asset_keys()[LOGOS].clone());
    // Exercise selection handling with an in-memory inventory. Real records
    // additionally require the complete SHA-256 inventory at load and commit.
    let path = format!("{VEHICLES}labels.json");
    let pin = hash(b"labels");
    record.files.insert(
        path.clone(),
        Entry {
            sha256: pin.clone(),
            owned: true,
        },
    );
    current.files.insert(
        path.clone(),
        FileState {
            path: path.clone(),
            sha256: Some(pin),
        },
    );
    current.record = Some(record);
    let plugin_only = mod_plan::plan(trust::VICKIMOD, &["vehicles".into()])?;
    assert!(current.reuse(&plugin_only).is_err());
    let reused = current.reuse(&plan)?;
    assert_eq!(reused, [LOGOS]);
    let legacy = mod_plan::plan_for_reuse(trust::VICKIMOD_WINDOWS_LOGOS, &choices)?;
    assert_eq!(current.reuse(&legacy)?, [LOGOS]);
    let updated = mod_plan::plan_for_reuse(&trust::logos_19()?, &choices)?;
    assert!(current.reuse(&updated)?.is_empty());
    current.files.get_mut(&path).unwrap().sha256 = None;
    assert_eq!(current.reuse(&legacy).is_ok(), cfg!(windows));
    assert!(current.reuse(&plan)?.is_empty());
    plan.show_reuse(&reused);
    assert!(plan.downloads.is_empty() && plan.tools().next().is_none());
    let summary = serde_json::to_value(plan)?;
    assert_eq!(summary["downloadBytes"], 0);
    assert_eq!(summary["estimatedOutputBytes"], 10_000_000);
    assert_eq!(summary["requiresToolApproval"], true);
    Ok(())
}

#[test]
fn stale_receipt_rolls_back_before_removing_player_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    apply(root, &package("0.1.0", "core")?, None)?;
    let snapshot = state(root)?;
    let old = snapshot.status(root, None)?.unwrap();
    let work = tempfile::tempdir_in(root)?;
    fs::write(root.join(receipt::FILE), b"different receipt")?;
    assert!(
        snapshot
            .remove(&old, true, work.path(), &CancellationToken::new())
            .is_err()
    );
    assert_eq!(fs::read(root.join(CORE))?, b"unchanged");
    assert_eq!(fs::read(root.join(receipt::FILE))?, b"different receipt");
    Ok(())
}

pub(in crate::mod_install) fn remove_selected(
    launcher: &crate::Launcher,
    root: &Path,
    ids: &[String],
    data: bool,
) -> Result<Removed> {
    let status = state(root)?.status(root, None)?.unwrap();
    commands::uninstall(
        launcher,
        status,
        commands::Removal::Plugins {
            ids: ids.to_vec(),
            remove_data: data,
        },
        &CancellationToken::new(),
    )
}

// Called by both optional offline installer tests with a real verified ZIP.
pub(in crate::mod_install) fn check_removal(
    launcher: &crate::Launcher,
    root: &Path,
    plugin: &str,
) -> Result<()> {
    let status = || {
        state(root)?
            .status(root, None)?
            .context("Expected an installed package")
    };
    let cancel = CancellationToken::new();
    let before = status()?;
    let plugin_id = plugin
        .strip_prefix("mods/vickimod_")
        .unwrap()
        .strip_suffix(".asi")
        .unwrap();
    assert_eq!(before.generated_plugins, [plugin_id]);
    let parked = root.join(format!("{plugin}.off"));
    fs::rename(root.join(plugin), &parked)?;
    let all = |remove_data| commands::Removal::All { remove_data };
    assert!(commands::uninstall(launcher, before, all(false), &cancel).is_err());
    assert!(parked.is_file() && root.join(CORE).is_file());
    let removed = commands::uninstall(launcher, status()?, all(false), &cancel)?;
    assert_eq!(removed.removed, 11);
    assert!(!parked.exists() && !root.join(CORE).exists());
    let kept = status()?;
    assert!(kept.selections.is_empty() && kept.generated > 0 && kept.missing.is_empty());
    assert_eq!(kept.generated, removed.kept);
    let deleted = commands::uninstall(launcher, kept, all(true), &cancel)?;
    assert_eq!((deleted.removed, deleted.kept), (removed.kept, 0));
    assert!(state(root)?.status(root, None)?.is_none());
    Ok(())
}

#[test]
fn logos_upgrade_only_retires_unchanged_owned_resources() -> Result<()> {
    let path = format!("{VEHICLES}model_123.bin");
    let mut old = Receipt::new(&package("0.1.0", LOGOS)?);
    let mut next = old.clone();
    let plan = mod_plan::plan(&trust::logos_19()?, &[LOGOS.into()])?;
    next.assets = plan.asset_keys();
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let work = tempfile::tempdir_in(root)?;
    let cancel = CancellationToken::new();
    fs::create_dir_all(root.join(VEHICLES))?;
    fs::write(root.join(&path), b"1.7")?;
    let pin = hash(b"1.7");
    old.files.insert(
        path.clone(),
        Entry {
            sha256: pin.clone(),
            owned: true,
        },
    );
    let mut snapshot = Snapshot::default();
    snapshot.files.insert(
        path.clone(),
        FileState {
            path: path.clone(),
            sha256: Some(pin),
        },
    );
    let mut unchanged = next.clone();
    unchanged.assets = old.assets.clone();
    assert!(
        snapshot
            .retire_obsolete(&old, &unchanged, &mut vec![])
            .is_err()
    );
    old.files.get_mut(&path).unwrap().owned = false;
    assert!(snapshot.retire_obsolete(&old, &next, &mut vec![]).is_err());
    old.files.get_mut(&path).unwrap().owned = true;
    let mut changes = vec![];
    snapshot.retire_obsolete(&old, &next, &mut changes)?;
    fs::write(root.join(&path), b"edited")?;
    assert!(transaction::reconcile(root, work.path(), &changes, &cancel).is_err());
    assert_eq!(fs::read(root.join(&path))?, b"edited");
    fs::write(root.join(&path), b"1.7")?;
    transaction::reconcile(root, work.path(), &changes, &cancel)?;
    assert!(!root.join(&path).exists());
    snapshot.files.get_mut(&path).unwrap().sha256 = None;
    changes.clear();
    snapshot.retire_obsolete(&old, &next, &mut changes)?;
    transaction::reconcile(root, work.path(), &changes, &cancel)?;
    Ok(())
}

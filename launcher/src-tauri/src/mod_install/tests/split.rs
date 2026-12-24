use super::*;

#[test]
#[ignore = "Set VICKI_TEST_SPLIT_RELEASE to a signed VIckiMOD release directory"]
fn local_split_release() -> Result<()> {
    isolated_install(check)
}

fn check(dir: &Path) -> Result<()> {
    let source = PathBuf::from(
        std::env::var_os("VICKI_TEST_SPLIT_RELEASE").context("Missing release folder")?,
    );
    let downloads = dir.join("downloads");
    fs::create_dir(&downloads)?;
    let copy = |name: &str| fs::copy(source.join(name), downloads.join(name));
    for name in [
        "vickimod-index.json",
        "vickimod-index.json.sig",
        "vicki-mod.json",
        "vicki-mod.json.sig",
        "vickimod-core-win64.zip",
        "vickimod-gps-win64.zip",
        "vickimod-story-win64.zip",
    ] {
        copy(name)?;
    }
    let index = downloads.join("vickimod-index.json");
    let manifest = downloads.join("vicki-mod.json");
    let review = mod_dependencies::review(&manifest, &index, None)?;
    assert_eq!(review.trust, Trust::Signed);
    let digest = review
        .index_sha256
        .context("Missing verified index digest")?;
    let open = |ids: &[&str], input| {
        let choices = ids.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        Package::open(&manifest, &index, &review.manifest, &choices, input)
    };
    assert!(open(&["vehicles"], None).is_err());
    let story = downloads.join("vickimod-story-win64.zip");
    fs::write(&story, b"changed")?;
    assert!(open(&["gps", "story"], None).is_err());
    copy("vickimod-story-win64.zip")?;
    let runtime = test_runtime(dir)?;
    let mut config = Config::default();
    config.paths.larp_exe = runtime.join("vicki.exe");
    fs::write(&config.paths.larp_exe, b"fixture")?;
    fs::write(
        dir.join("launcher-config.json"),
        serde_json::to_vec(&config)?,
    )?;
    let launcher = Launcher::new(dir.to_owned());
    let execute = |pkg: Package, report: &dyn Fn(&'static str)| -> Result<Summary> {
        let preview = pkg.preview(&config)?;
        assert!(preview.tool.is_none() && preview.game_dir.is_none());
        install(
            &launcher,
            pkg,
            &dir.join("cache"),
            Approval {
                preview,
                native: true,
                tool: None,
                generator: None,
            },
            &CancellationToken::new(),
            &report,
        )
    };
    let receipt = runtime.join("vickimod-install.json");
    let gps = runtime.join("mods/vickimod_gps.asi");
    let parked = runtime.join("mods/vickimod_gps.asi.off");
    let first = || open(&["gps", "story"], None);
    assert_eq!(first()?.preview(&config)?.package_sha256, digest);
    // Break the final staged plugin after all approvals. Earlier changes,
    // including the shared Core and GPS, must be rolled back together.
    let failure = execute(first()?, &|stage| {
        assert_eq!(stage, "installing");
        let work = fs::read_dir(&runtime)
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().starts_with(".vickimod-install-"))
            .unwrap();
        fs::write(work.path().join("stage/mods/vickimod_story.asi"), b"changed").unwrap();
    });
    assert!(failure.is_err() && !gps.exists() && !receipt.exists());
    assert!(!runtime.join("mods/vickimod_core.dll").exists());
    let quiet = |stage| assert_eq!(stage, "installing");
    assert_eq!(execute(first()?, &quiet)?.installed, 12);
    fs::rename(&gps, &parked)?;
    fs::remove_file(downloads.join("vickimod-gps-win64.zip"))?;
    fs::remove_file(story)?;
    let settings = runtime.join("mods/vickimod/gps.json");
    fs::write(&settings, b"preserve")?;
    let mut ids = vec![
        "activities",
        "coop",
        "districts",
        "properties",
        "robberies",
        "vehicles",
    ];
    for id in ids.iter().chain(["interiors"].iter()) {
        copy(&format!("vickimod-{id}-win64.zip"))?;
    }
    let local = dir.join("catalog.json");
    fs::write(
        &local,
        serde_json::to_vec(&interiors::validate::tests::catalog())?,
    )?;
    ids.push("interiors/catalog/existing");
    let added = execute(open(&ids, Some(local))?, &quiet)?;
    assert_eq!((added.installed, added.reused), (8, 10));
    let reuse = open(&["interiors", "vehicles"], None)?;
    assert_eq!(reuse.preview(&config)?.reused_assets, [managed::INTERIORS]);
    assert_eq!(execute(reuse, &quiet)?.installed, 0);
    assert!(parked.exists() && !gps.exists());
    assert_eq!(fs::read(&settings)?, b"preserve");
    assert!(!runtime.join("tools").exists() && !dir.join("cache").exists());
    let record: serde_json::Value = serde_json::from_slice(&fs::read(&receipt)?)?;
    assert_eq!(record["files"].as_object().unwrap().len(), 20);
    assert_eq!(record["selections"].as_array().unwrap().len(), 11);
    assert_eq!(record["packagePins"].as_object().unwrap().len(), 10);
    if let Some(next) = std::env::var_os("VICKI_TEST_SPLIT_UPDATE") {
        use sha2::{Digest, Sha256};
        let source = PathBuf::from(next);
        let manifest = source.join("vicki-mod.json");
        let index = source.join("vickimod-index.json");
        let review = mod_dependencies::review(&manifest, &index, None)?;
        let catalog = runtime.join(managed::CATALOG);
        let before = fs::read(&catalog)?;
        let old =
            managed::commands::installed_release(&launcher, &CancellationToken::new())?.unwrap();
        let choices = mod_plan::index::PACKAGES.map(str::to_owned);
        let pkg = Package::open(&manifest, &index, &review.manifest, &choices, None)?;
        let gps_hash = pkg.payload["mods/vickimod_gps.asi"].clone();
        let preview = pkg.preview(&config)?;
        assert_eq!(preview.receipt_sha256, Some(old.receipt_sha256));
        assert_eq!(preview.previous_version, Some(old.version));
        assert_eq!(preview.reused_assets, [managed::INTERIORS]);
        assert!(preview.catalog.is_none());
        execute(pkg, &quiet)?;
        let updated =
            managed::commands::installed_release(&launcher, &CancellationToken::new())?.unwrap();
        assert_eq!(updated.version, review.catalog.version());
        assert_eq!(updated.package_pins, review.package_pins());
        assert_eq!(Some(updated.package_sha256), review.index_sha256);
        assert!(parked.exists() && !gps.exists());
        assert_eq!(
            format!("{:x}", Sha256::digest(fs::read(&parked)?)),
            gps_hash
        );
        assert_eq!(fs::read(&settings)?, b"preserve");
        assert_eq!(fs::read(&catalog)?, before);
        eprintln!(
            "Upgraded all plugins to {} with existing settings, disabled GPS and compatible catalog",
            updated.version
        );
        let ids = ["interiors".to_owned(), "story".to_owned()];
        managed::tests::remove_selected(&launcher, &runtime, &ids, false)?;
        let remaining =
            managed::commands::installed_release(&launcher, &CancellationToken::new())?.unwrap();
        assert_eq!(remaining.package_pins.len(), 8);
        for id in &ids {
            assert!(!remaining.selections.contains(id));
            assert!(
                !runtime
                    .join(mod_plan::index::plugin_destination(id).unwrap())
                    .exists()
            );
        }
        assert!(runtime.join("mods/vickimod_core.dll").is_file());
        assert_eq!(fs::read(&catalog)?, before);
        let restore = Package::open(&manifest, &index, &review.manifest, &ids, None)?;
        assert_eq!(
            restore.preview(&config)?.reused_assets,
            [managed::INTERIORS]
        );
        assert_eq!(execute(restore, &quiet)?.installed, 2);
        let restored =
            managed::commands::installed_release(&launcher, &CancellationToken::new())?.unwrap();
        assert_eq!(restored.package_pins, updated.package_pins);
        assert_eq!(fs::read(catalog)?, before);
        assert!(parked.exists() && !gps.exists());
        assert_eq!(fs::read(settings)?, b"preserve");
        eprintln!(
            "Removed and restored Interiors and Story with retained catalog, pins and disabled GPS"
        );
    }
    Ok(())
}

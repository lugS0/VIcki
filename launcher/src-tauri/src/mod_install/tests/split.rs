use super::*;

#[test]
#[ignore = "Set VODKA_TEST_SPLIT_RELEASE to a signed Six Mods release directory"]
fn local_split_release() -> Result<()> {
    isolated_install(check)
}

fn check(dir: &Path) -> Result<()> {
    let source = PathBuf::from(
        std::env::var_os("VODKA_TEST_SPLIT_RELEASE").context("Missing release folder")?,
    );
    let downloads = dir.join("downloads");
    fs::create_dir(&downloads)?;
    let copy = |name: &str| fs::copy(source.join(name), downloads.join(name));
    for name in [
        "six-mods-index.json",
        "six-mods-index.json.sig",
        "vodka-mod.json",
        "vodka-mod.json.sig",
        "six-core-win64.zip",
        "six-gps-win64.zip",
        "six-story-win64.zip",
    ] {
        copy(name)?;
    }
    let index = downloads.join("six-mods-index.json");
    let manifest = downloads.join("vodka-mod.json");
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
    let story = downloads.join("six-story-win64.zip");
    fs::write(&story, b"changed")?;
    assert!(open(&["gps", "story"], None).is_err());
    copy("six-story-win64.zip")?;
    let runtime = test_runtime(dir)?;
    let mut config = Config::default();
    config.paths.larp_exe = runtime.join("vodka.exe");
    fs::write(&config.paths.larp_exe, b"fixture")?;
    fs::write(
        dir.join("launcher-config.json"),
        serde_json::to_vec(&config)?,
    )?;
    let launcher = Launcher::new(dir.to_owned());
    let execute = |pkg: Package, report: &dyn Fn(&'static str)| -> Result<Summary> {
        let preview = pkg.preview(&config)?;
        assert_eq!(preview.package_sha256, digest);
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
    let receipt = runtime.join("six-mods-install.json");
    let gps = runtime.join("mods/six_gps.asi");
    let parked = runtime.join("mods/six_gps.asi.off");
    let first = || open(&["gps", "story"], None);
    // Break the final staged plugin after all approvals. Earlier changes,
    // including the shared Core and GPS, must be rolled back together.
    let failure = execute(first()?, &|stage| {
        assert_eq!(stage, "installing");
        let work = fs::read_dir(&runtime)
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().starts_with(".six-install-"))
            .unwrap();
        fs::write(work.path().join("stage/mods/six_story.asi"), b"changed").unwrap();
    });
    assert!(failure.is_err() && !gps.exists() && !receipt.exists());
    assert!(!runtime.join("mods/six_core.dll").exists());
    let quiet = |stage| assert_eq!(stage, "installing");
    assert_eq!(execute(first()?, &quiet)?.installed, 12);
    fs::rename(&gps, &parked)?;
    fs::remove_file(downloads.join("six-gps-win64.zip"))?;
    fs::remove_file(story)?;
    let settings = runtime.join("mods/six_mods/gps.json");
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
        copy(&format!("six-{id}-win64.zip"))?;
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
    assert_eq!(fs::read(settings)?, b"preserve");
    assert!(!runtime.join("tools").exists() && !dir.join("cache").exists());
    let record: serde_json::Value = serde_json::from_slice(&fs::read(receipt)?)?;
    assert_eq!(record["files"].as_object().unwrap().len(), 20);
    assert_eq!(record["selections"].as_array().unwrap().len(), 11);
    Ok(())
}

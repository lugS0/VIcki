use super::*;
mod split;
use std::{fs, thread, time::Duration};

pub(super) fn preview() -> Preview {
    Preview {
        previous_version: None,
        receipt_sha256: None,
        reused_assets: vec![],
        repaired: vec![],
        replaced: vec![],
        disabled: vec![],
        state_sha256: "5".repeat(64),
        trust: Trust::Pinned,
        package_sha256: "1".repeat(64),
        runtime: "runtime".into(),
        game_dir: Some("game".into()),
        paths: vec!["mods/vickimod_vehicles.asi".into()],
        catalog: None,
        inputs: vec!["2".repeat(64)],
        tool: Some(Tool {
            path: "tools/vickimod-logos.exe".into(),
            sha256: "3".repeat(64),
        }),
    }
}

#[test]
fn approval_covers_native_code_tool_inputs_targets_and_package() {
    let expected = preview();
    let mut approval = Approval {
        preview: expected.clone(),
        native: false,
        tool: None,
        generator: None,
    };
    assert!(approval.check(&expected).is_err());
    approval.native = true;
    assert!(approval.check(&expected).is_err());
    approval.tool = Some("0".repeat(64));
    assert!(approval.check(&expected).is_err());
    approval.tool = Some("3".repeat(64));
    assert!(approval.check(&expected).is_ok());
    for change in [
        Preview {
            receipt_sha256: Some("a".repeat(64)),
            ..preview()
        },
        Preview {
            trust: Trust::Signed,
            ..preview()
        },
        Preview {
            runtime: "other".into(),
            ..preview()
        },
        Preview {
            game_dir: Some("other".into()),
            ..preview()
        },
        Preview {
            inputs: vec![],
            ..preview()
        },
        Preview {
            package_sha256: "4".repeat(64),
            ..preview()
        },
        Preview {
            paths: vec![],
            ..preview()
        },
    ] {
        assert!(approval.check(&change).is_err());
    }
    let mut mixed = expected.clone();
    let generator = "4".repeat(64);
    mixed.catalog = Some(
        serde_json::from_value(serde_json::json!({
            "source":"generate","path":"tools/vickimod-catalog.exe","sha256":generator,
            "placements":null
        }))
        .unwrap(),
    );
    approval.preview = mixed.clone();
    assert!(approval.check(&mixed).is_err());
    approval.generator = Some("3".repeat(64));
    assert!(approval.check(&mixed).is_err());
    approval.generator = Some(generator);
    assert!(approval.check(&mixed).is_ok());
    approval.tool = None;
    assert!(approval.check(&mixed).is_err());
    approval.tool = Some("3".repeat(64));
    approval.generator = None;
    let mut plain = preview();
    plain.tool = None;
    approval.preview = plain.clone();
    assert!(approval.check(&plain).is_err());
    approval.tool = None;
    assert!(approval.check(&plain).is_ok());
}

#[test]
fn close_and_install_are_mutually_exclusive() {
    let batches = mod_dependencies::Batches::default();
    let lease = batches.start_install(42).unwrap();
    assert!(!batches.begin_close(|| panic!("must not begin closing")));
    assert!(!lease.cancel.is_cancelled());
    drop(lease);
    assert!(!batches.begin_close(|| false));
    assert!(batches.begin_close(|| true));
    assert!(batches.start_install(43).is_err());
}

#[test]
#[ignore = "Child process for the installer cancellation test"]
fn waiting_tool() -> Result<()> {
    let Ok(lock) = fs::File::open("worker.lock") else {
        return Ok(());
    };
    lock.lock()?;
    fs::File::create_new("worker.ready")?;
    thread::sleep(Duration::from_secs(15));
    Ok(())
}

#[test]
fn cancel_reaps_a_running_tool_before_returning() -> Result<()> {
    let stage = tempfile::tempdir()?;
    let lock = fs::File::create_new(stage.path().join("worker.lock"))?;
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command.args(["--exact", "mod_install::tests::waiting_tool", "--ignored"]);
    let token = CancellationToken::new();
    let result = thread::scope(|scope| {
        let worker = scope.spawn(|| {
            run_tool(
                command,
                stage.path(),
                "test",
                Duration::from_secs(20),
                &token,
            )
        });
        while !worker.is_finished() && !stage.path().join("worker.ready").is_file() {
            thread::sleep(Duration::from_millis(10));
        }
        token.cancel();
        worker.join().unwrap()
    });
    assert_eq!(
        result.unwrap_err().to_string(),
        "Mod installation canceled."
    );
    lock.try_lock()?;
    Ok(())
}

#[test]
fn checks_only_required_archives_for_the_selected_game() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut config = crate::Config::default();
    config.paths.game_dir = dir.path().to_owned();
    #[cfg(target_os = "linux")]
    {
        config.linux.game_file = dir.path().join("Custom.EXE");
        fs::write(&config.linux.game_file, b"fixture")?;
    }
    #[cfg(windows)]
    fs::write(dir.path().join(crate::config::GAME_EXE), b"fixture")?;
    let identity = dir.path().join("MicrosoftGame.Config");
    fs::write(
        &identity,
        format!(r#"<Identity Version="{}"/>"#, env!("VICKI_GAME_VERSION")),
    )?;
    fs::write(dir.path().join("levels.rpf"), b"fixture")?;
    fs::create_dir_all(dir.path().join("data/ttdb/vehicles"))?;
    for name in [
        "data.rpf",
        "packs.rpf",
        "data/ttdb/vehicles/ttdb_vehicles.ttpf",
        "data/ttdb/vehicles/ttdb_vehicles_loose_0_1.ttpf",
        "data/ttdb/vehicles/ttdb_vehicles_loose_1_1.ttpf",
    ] {
        fs::write(dir.path().join(name), b"fixture")?;
    }
    assert_eq!(game_folder(&config, false, true)?, dir.path());
    assert!(game_folder(&config, true, true).is_err());
    fs::write(dir.path().join("common.rpf"), b"fixture")?;
    assert_eq!(game_folder(&config, true, true)?, dir.path());
    fs::remove_file(dir.path().join("packs.rpf"))?;
    assert_eq!(game_folder(&config, true, false)?, dir.path());
    assert!(game_folder(&config, false, true).is_err());
    fs::write(identity, r#"<Identity Version="0.0.0.0"/>"#)?;
    assert!(game_folder(&config, true, false).is_err());
    Ok(())
}

#[test]
#[ignore = "Set VICKI_TEST_MOD_ZIP and VICKI_TEST_GAME_FOLDER for a full offline scan"]
fn live_vickimod_interiors_install() -> Result<()> {
    isolated_install(check_vickimod_interiors)
}

fn isolated_install(check: fn(&Path) -> Result<()>) -> Result<()> {
    #[cfg(windows)]
    {
        let dir = tempfile::tempdir()?;
        check(dir.path())
    }
    #[cfg(target_os = "linux")]
    {
        // Runtime selection on Linux is relative to the launcher executable.
        crate::tests_contract::isolated(
            |child, _| {
                child.arg("--ignored").env_remove("VODKA_DEV_ROOT");
            },
            |dir| check(dir).unwrap(),
        );
        Ok(())
    }
}

fn check_vickimod_interiors(dir: &Path) -> Result<()> {
    let env = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .with_context(|| format!("Set {name}"))
    };
    let zip = env("VICKI_TEST_MOD_ZIP")?;
    let manifest = dir.join("vicki-mod.json");
    let text = trust::VICKIMOD;
    fs::write(&manifest, text)?;
    let cache = dir.join("cache");
    let pkg = Package::open(&manifest, &zip, text, &["interiors".into()], None)?;
    let runtime = test_runtime(dir)?;
    let mut config = Config::default();
    config.paths.larp_exe = runtime.join("vicki.exe");
    fs::write(&config.paths.larp_exe, b"fixture")?;
    config.paths.game_dir = env("VICKI_TEST_GAME_FOLDER")?;
    fs::write(
        dir.join("launcher-config.json"),
        serde_json::to_vec(&config)?,
    )?;
    let launcher = Launcher::new(dir.to_owned());
    let preview = pkg.preview(&config)?;
    let generator = preview
        .catalog
        .as_ref()
        .unwrap()
        .generator_digest()
        .map(str::to_owned);
    assert!(generator.is_some());
    assert!(preview.inputs.is_empty());
    let token = CancellationToken::new();
    let summary = install(
        &launcher,
        pkg,
        &cache,
        Approval {
            preview,
            native: true,
            tool: None,
            generator,
        },
        &token,
        &|stage| eprintln!("VIckiMOD Interiors: {stage}"),
    )?;
    assert_eq!((summary.installed, summary.reused), (12, 0));
    assert!(!cache.exists());
    let catalog = runtime.join("mods/vickimod/catalog/generated/interiors_catalog.json");
    let data = fs::read(&catalog)?;
    let count = interiors::validate::validate(&data)?;
    eprintln!("Validated {count} placements ({} bytes)", data.len());
    assert_eq!(count, 2590);
    if let Some(reference) = std::env::var_os("VICKI_TEST_CATALOG_REFERENCE") {
        let expected = serde_json::from_slice::<serde_json::Value>(&fs::read(reference)?)?;
        let actual = serde_json::from_slice::<serde_json::Value>(&data)?;
        ensure!(
            actual == expected,
            "Installed catalog differs from the reference"
        );
    }
    assert_eq!(fs::read_dir(catalog.parent().unwrap())?.count(), 1);
    assert!(runtime.join("mods/vickimod_interiors.asi").is_file());
    assert!(!runtime.join("mods/vickimod_vehicles.asi").exists());
    assert!(!runtime.join("tools").exists());
    assert!(!fs::read_dir(&runtime)?.any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".vickimod-install-")
    }));
    let automatic = Package::open(&manifest, &zip, text, &["interiors".into()], None)?;
    let preview = automatic.preview(&config)?;
    assert_eq!(preview.reused_assets, [managed::INTERIORS]);
    assert!(preview.catalog.is_none() && preview.game_dir.is_none());
    let summary = install(
        &launcher,
        automatic,
        &cache,
        Approval {
            preview,
            native: true,
            tool: None,
            generator: None,
        },
        &token,
        &|s| assert_eq!(s, "installing"),
    )?;
    assert_eq!((summary.installed, summary.reused), (0, 12));
    assert_eq!(fs::read(&catalog)?, data);
    let reuse = Package::open(
        &manifest,
        &zip,
        text,
        &["interiors/catalog/existing".into()],
        Some(catalog),
    )?;
    let preview = reuse.preview(&config)?;
    assert!(preview.replaced.is_empty());
    assert!(preview.tool.is_none() && preview.game_dir.is_none() && preview.inputs.is_empty());
    let result = install(
        &launcher,
        reuse,
        &cache,
        Approval {
            preview,
            native: true,
            tool: None,
            generator: None,
        },
        &token,
        &|s| assert_eq!(s, "installing"),
    )?;
    assert_eq!((result.installed, result.reused), (0, 12));
    managed::tests::check_removal(&launcher, &runtime, "mods/vickimod_interiors.asi")?;
    assert!(!cache.exists());
    Ok(())
}

fn test_runtime(dir: &Path) -> Result<PathBuf> {
    let runtime = dir.join("install");
    #[cfg(windows)]
    fs::create_dir(&runtime)?;
    #[cfg(target_os = "linux")]
    {
        let linux = runtime.join("linux");
        fs::create_dir(&linux)?;
        fs::create_dir(runtime.join("shader-replace"))?;
        for (name, script) in [
            ("common.sh", include_str!("../../../../linux/common.sh")),
            ("setup.sh", include_str!("../../../../linux/setup.sh")),
            ("run.sh", include_str!("../../../../linux/run.sh")),
        ] {
            fs::write(linux.join(name), script.replace("\r\n", "\n"))?;
        }
    }
    Ok(runtime)
}

#[test]
#[ignore = "Requires the reviewed VIckiMOD package, matching logo inputs and a local game folder"]
fn offline_vickimod_vehicles_install() -> Result<()> {
    isolated_install(check_vickimod_vehicles)
}

fn check_vickimod_vehicles(dir: &Path) -> Result<()> {
    let env = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .with_context(|| format!("Set {name}"))
    };
    let manifest_path = env("VICKI_TEST_MOD_MANIFEST")?;
    let zip = env("VICKI_TEST_MOD_ZIP")?;
    let text = fs::read_to_string(&manifest_path)?;
    let names = std::env::var_os("VICKI_TEST_VEHICLE_NAMES");
    let selector = if names.is_some() {
        "vehicles/real-car-logos/names"
    } else {
        "vehicles/real-car-logos"
    };
    let open =
        |choice: &str| Package::open(&manifest_path, &zip, &text, &[choice.to_owned()], None);
    let runtime = test_runtime(dir)?;
    let cache = dir.join("inputs");
    fs::create_dir(&cache)?;
    let mut config = Config::default();
    config.paths.larp_exe = runtime.join("vicki.exe");
    fs::write(&config.paths.larp_exe, b"fixture")?;
    config.paths.game_dir = env("VICKI_TEST_GAME_FOLDER")?;
    let ini = dir.join("launcher-config.json");
    let bytes = serde_json::to_vec(&config)?;
    fs::write(&ini, &bytes)?;
    let launcher = Launcher::new(dir.to_owned());
    let settings = runtime.join("mods/vickimod/vehicles.json");
    fs::create_dir_all(settings.parent().unwrap())?;
    fs::write(&settings, b"player settings")?;
    let execute = |pkg: Package, cancel: &CancellationToken, report: &dyn Fn(&'static str)| {
        let preview = pkg.preview(&config)?;
        let tool = preview.tool.as_ref().map(|t| t.sha256.clone());
        install(
            &launcher,
            pkg,
            &cache,
            Approval {
                preview,
                native: true,
                tool,
                generator: None,
            },
            cancel,
            &report,
        )
    };
    let token = CancellationToken::new();
    let log = |stage| eprintln!("VIckiMOD Vehicles: {stage}");
    let core = execute(open("core")?, &token, &log)?;
    assert_eq!((core.installed, core.reused), (10, 0));
    assert!(!runtime.join("mods/vickimod_vehicles.asi").exists());
    let pkg = open(selector)?;
    let tool = pkg.preview(&config)?.tool.unwrap();
    let expected = if cfg!(windows) {
        "tools/vickimod-logos.exe"
    } else {
        "tools/vickimod-logos"
    };
    assert_eq!(tool.path, expected);
    let inputs = &pkg.plan.downloads;
    let logos = cache.join(&inputs[0].sha256);
    fs::write(&logos, b"changed")?;
    let failure = execute(open(selector)?, &token, &log).unwrap_err();
    assert!(format!("{failure:#}").contains("Dependency"), "{failure:#}");
    assert!(!runtime.join("mods/vickimod_vehicles.asi").exists());
    fs::copy(env("VICKI_TEST_LOGOS")?, &logos)?;
    if let Some(path) = names.as_ref() {
        fs::copy(path, cache.join(&inputs[1].sha256))?;
    }
    let summary = execute(pkg, &token, &log)?;
    assert_eq!((summary.installed, summary.reused), (4, 10));
    let data = settings.parent().unwrap();
    assert_eq!(
        data.join("vehicle-assets/models.json").exists(),
        names.is_some()
    );
    assert!(data.join("real-car-logos-credits.txt").is_file());
    assert!(runtime.join("mods/vickimod_vehicles.asi").is_file());
    assert!(!runtime.join("mods/vickimod_interiors.asi").exists());
    assert!(!runtime.join("tools").exists());
    assert_eq!(fs::read(&settings)?, b"player settings");
    assert_eq!(fs::read(&ini)?, bytes);
    let preview = open(selector)?.preview(&config)?;
    assert_eq!(preview.reused_assets, [managed::LOGOS]);
    assert!(preview.tool.is_none() && preview.inputs.is_empty() && preview.game_dir.is_none());
    fs::rename(&logos, cache.join("held.zip"))?;
    let unchanged = execute(open(selector)?, &token, &|s| assert_eq!(s, "installing"))?;
    assert_eq!((unchanged.installed, unchanged.reused), (0, 14));
    fs::rename(cache.join("held.zip"), &logos)?;
    let missing = data.join("vehicle-assets/labels.json");
    let labels = fs::read(&missing)?;
    fs::remove_file(&missing)?;
    let repair = open(selector)?.preview(&config)?;
    assert!(repair.replaced.is_empty());
    assert_eq!(
        repair.repaired,
        ["mods/vickimod/vehicle-assets/labels.json"]
    );
    assert!(repair.tool.is_some() && !repair.inputs.is_empty() && repair.reused_assets.is_empty());
    let fixed = execute(open(selector)?, &token, &log)?;
    assert_eq!((fixed.installed, fixed.reused), (1, 13));
    assert_eq!(fs::read(&missing)?, labels);
    fs::create_dir_all(data.join("vehicle-assets/stream"))?;
    let user_cache = data.join("vehicle-assets/stream/preserve.bin");
    fs::write(&user_cache, b"session")?;
    managed::tests::check_removal(&launcher, &runtime, "mods/vickimod_vehicles.asi")?;
    assert!(!missing.exists());
    assert_eq!(fs::read(user_cache)?, b"session");
    assert!(open(selector)?.preview(&config)?.tool.is_some());
    assert_eq!(fs::read(&settings)?, b"player settings");
    assert!(!fs::read_dir(runtime)?.any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".vickimod-install-")
    }));
    Ok(())
}

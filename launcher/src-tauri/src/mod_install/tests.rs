use super::*;
#[cfg(windows)]
use std::fs;

fn preview() -> Preview {
    Preview {
        trust: Trust::Pinned,
        package_sha256: "1".repeat(64),
        runtime: "runtime".into(),
        game_dir: Some("game".into()),
        paths: vec!["mods/six_vehicles.asi".into()],
        inputs: vec!["2".repeat(64)],
        tool: Some(Tool {
            path: "tools/six-logos.exe".into(),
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

#[cfg(windows)]
#[test]
#[ignore = "Requires the reviewed Six Mods package, v1.7 inputs and a local game folder"]
fn offline_six_vehicles_install() -> Result<()> {
    let env = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .with_context(|| format!("Set {name}"))
    };
    let manifest_path = env("VODKA_TEST_MOD_MANIFEST")?;
    let zip = env("VODKA_TEST_MOD_ZIP")?;
    let text = fs::read_to_string(&manifest_path)?;
    let names = std::env::var_os("VODKA_TEST_VEHICLE_NAMES");
    let selector = if names.is_some() {
        "vehicles/real-car-logos/names"
    } else {
        "vehicles/real-car-logos"
    };
    let open = |choice: &str| Package::open(&manifest_path, &zip, &text, &[choice.to_owned()]);
    let dir = tempfile::tempdir()?;
    let runtime = dir.path().join("Test runtime");
    let cache = dir.path().join("inputs");
    fs::create_dir(&runtime)?;
    fs::create_dir(&cache)?;
    let mut config = Config::default();
    config.paths.larp_exe = runtime.join("vodka.exe");
    fs::write(&config.paths.larp_exe, b"fixture")?;
    config.paths.game_dir = env("VODKA_TEST_GAME_FOLDER")?;
    let ini = dir.path().join("launcher-config.json");
    let bytes = serde_json::to_vec(&config)?;
    fs::write(&ini, &bytes)?;
    let launcher = Launcher::new(dir.path().to_owned());
    let settings = runtime.join("mods/six_mods/vehicles.json");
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
            },
            cancel,
            &report,
        )
    };
    let token = CancellationToken::new();
    let log = |stage| eprintln!("Six Vehicles: {stage}");
    let core = execute(open("core")?, &token, &log)?;
    assert_eq!((core.installed, core.reused), (10, 0));
    assert!(!runtime.join("mods/six_vehicles.asi").exists());
    let pkg = open(selector)?;
    let inputs = &pkg.plan.downloads;
    let logos = cache.join(&inputs[0].sha256);
    fs::write(&logos, b"changed")?;
    let failure = execute(open(selector)?, &token, &log).unwrap_err();
    assert!(format!("{failure:#}").contains("Dependency"), "{failure:#}");
    assert!(!runtime.join("mods/six_vehicles.asi").exists());
    fs::copy(env("VODKA_TEST_LOGOS")?, &logos)?;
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
    assert!(runtime.join("mods/six_vehicles.asi").is_file());
    assert!(!runtime.join("mods/six_interiors.asi").exists());
    assert!(!runtime.join("tools").exists());
    assert_eq!(fs::read(&settings)?, b"player settings");
    assert_eq!(fs::read(&ini)?, bytes);
    assert!(open(selector)?.preview(&config).is_err());
    assert!(!fs::read_dir(runtime)?.any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".six-install-")
    }));
    Ok(())
}
